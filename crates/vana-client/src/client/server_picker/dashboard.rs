//! The pre-login Android launcher. The game starts only on an explicit Play action.
use super::*;
use egui::{ColorImage, TextureHandle, pos2};

pub(super) fn step(i: usize, key: Key) -> usize {
    match key {
        Key::ArrowRight => [1, 2, 2, 4, 4, 5][i],
        Key::ArrowLeft => [0, 0, 1, 0, 3, 3][i],
        Key::ArrowDown => [0, 3, 4, 3, 5, 5][i],
        Key::ArrowUp => [0, 1, 2, 1, 2, 4][i],
        Key::Tab => (i + 1) % 6,
        _ => i,
    }
}
pub(super) fn art(ctx: &egui::Context) -> Option<TextureHandle> {
    texture(ctx, "Vana landscapes", include_bytes!("../../../assets/dashboard.png"))
}

fn texture(ctx: &egui::Context, name: &str, png: &[u8]) -> Option<TextureHandle> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(png));
    dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let image =
        ColorImage::from_rgba_unmultiplied([info.width as usize, info.height as usize], &buf[..info.buffer_size()]);
    Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
}
pub(super) const GOLD: C = C::from_rgb(255, 206, 135);
pub(super) const MUTE: C = C::from_rgb(190, 211, 227);
pub(super) const SKY: C = C::from_rgb(112, 231, 246);
pub(super) fn landscape_uv(id: usize, rect: Rect) -> Rect {
    let (x, y) = ((id % 2) as f32 * 0.5, (id / 2) as f32 * 0.5);
    let w = rect.width() / rect.height();
    Rect::from_center_size(pos2(x + 0.25, y + 0.25), vec2((w / 1.5).min(1.), (1.5 / w).min(1.)) * 0.491)
}
fn tile(p: &egui::Painter, rect: Rect, art: Option<&TextureHandle>, id: usize, focused: bool, u: f32) {
    let round = 14. * u;
    let mut shape = egui::epaint::RectShape::filled(rect, round, C::from_rgb(24, 45, 73));
    if let Some(t) = art
        && id < 4
    {
        let uv = landscape_uv(id, rect);
        shape = egui::epaint::RectShape::filled(rect, round, C::WHITE).with_texture(t.id(), uv);
    }
    p.add(shape);
    if id == 4 {
        let center = rect.right_top() + vec2(-42., 33.) * u;
        let ink = C::from_rgb(61, 103, 141);
        for i in 0..3 {
            let y = (i as f32 - 1.) * 13. * u;
            let x = [-9., 10., -3.][i] * u;
            p.line_segment([center + vec2(-24. * u, y), center + vec2(24. * u, y)], Stroke::new(2.4 * u, ink));
            p.circle(center + vec2(x, y), 5. * u, C::from_rgb(24, 45, 73), Stroke::new(2.1 * u, SKY));
        }
    }
    // One continuous gradient with rounded lower corners leaves the skyline bright.
    let mut shade = egui::Mesh::default();
    let mut row = |y: f32, inset: f32, alpha: u8| {
        let color = C::from_rgba_unmultiplied(3, 12, 26, if id == 4 { alpha / 2 } else { alpha });
        let i = shade.vertices.len() as u32;
        shade.colored_vertex(pos2(rect.left() + inset, y), color);
        shade.colored_vertex(pos2(rect.right() - inset, y), color);
        if i >= 2 {
            shade.add_triangle(i - 2, i - 1, i);
            shade.add_triangle(i, i - 1, i + 1);
        }
    };
    row(rect.top() + round, 0., 0);
    row(rect.top() + rect.height() * 0.56, 0., 180);
    for n in 0..=8 {
        let angle = n as f32 * std::f32::consts::FRAC_PI_2 / 8.;
        row(rect.bottom() - round * (1. - angle.sin()), round * (1. - angle.cos()), 235);
    }
    p.add(egui::Shape::mesh(shade));
    let edge = if focused { GOLD } else { C::from_white_alpha(46) };
    p.rect_stroke(rect, round, Stroke::new(if focused { 2.1 * u } else { 0.8 * u }, edge), StrokeKind::Inside);
}

impl Picker {
    pub(in crate::client) fn dashboard(cfg: &Config) -> Self {
        let mut p = Self::new(cfg);
        p.launcher = true;
        #[cfg(target_os = "android")]
        {
            p.app_update = super::app_update::Updates::launcher();
        }
        p.enter(Page::Dashboard);
        p
    }
    pub(in crate::client) fn in_launcher(&self) -> bool {
        self.launcher
    }
    pub(super) fn ready(&self, cfg: &Config) -> bool {
        let profile = ServerProfile::from_config(cfg);
        let f = cfg.ffxi_dir();
        cfg.installed
            && !cfg.server_files_needed.contains(&profile.key())
            && cfg.login_adapter().is_ok()
            && firstrun::install_complete(&f)
            && horizon::check_owner(f.parent().unwrap(), &profile.host).is_ok()
    }
    pub(super) fn primary(&mut self, cfg: &Config) -> Action {
        if self.ready(cfg) {
            let profile = ServerProfile::from_config(cfg);
            if cfg.automatic_updates
                && let Some(dir) = cfg.ffxi_dir().parent()
                && let Some(provider) = Provider::registered(&profile, dir)
                && let Some(root) = dir.parent()
            {
                self.chosen = profile;
                self.start_download(cfg, provider, Some(root.to_owned()), Request::Play);
                return Action::Stay;
            }
            return Action::Play;
        }
        self.open_storage(Page::Home);
        Action::Stay
    }
    pub(super) fn home(&mut self, ctx: &egui::Context, cfg: &Config) -> Action {
        if self.logo.is_none() {
            self.logo = texture(ctx, "Vana Client", include_bytes!("../../../assets/icon-256.png"));
        }
        // Avoid reading markers in Android shared storage on every frame. Play checks again.
        let ready = match self.ready_cache {
            Some((when, ready)) if when.elapsed().as_secs() < 2 => ready,
            _ => {
                let ready = self.ready(cfg);
                self.ready_cache = Some((std::time::Instant::now(), ready));
                ready
            }
        };
        let mut clicked = None;
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                if let egui::Event::Key { key, pressed: true, repeat, .. } = e {
                    match key {
                        Key::Enter | Key::Space if !repeat => clicked = Some(self.nav.row),
                        Key::Escape => clicked = Some(6),
                        Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Tab => {
                            self.nav.row = step(self.nav.row, *key)
                        }
                        _ => return true,
                    }
                    return false;
                }
                true
            })
        });
        let rect = ctx.content_rect();
        let u = (rect.width() / 800.).min(rect.height() / 400.).max(0.1);
        let w = (rect.width() / u - 44.).min(900.);
        let start = rect.center() - vec2(w, 400.) * (0.5 * u);
        let point = |x: f32, y: f32| start + vec2(x, y) * u;
        let area = |x, y, dx, dy| Rect::from_min_size(point(x, y), vec2(dx, dy) * u);
        egui::Area::new(egui::Id::unique("vana dashboard"))
            .fixed_pos(rect.min)
            .movable(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_size(rect.size());
                let p = ui.painter().clone();
                p.rect_filled(rect, 0., C::from_rgb(8, 17, 29));
                let label = |x, y, align, text: &str, size, color| {
                    p.text(point(x, y), align, text, FontId::proportional(size * u), color);
                };
                let left = Align2::LEFT_CENTER;
                let right = Align2::RIGHT_CENTER;
                let mut press = |id: usize, r: Rect| {
                    let res = ui.interact(r, ui.scope_id().with(id), egui::Sense::click());
                    if res.clicked() {
                        clicked = Some(id);
                    }
                    self.nav.row == id || res.is_pointer_button_down_on()
                };
                if let Some(logo) = &self.logo {
                    let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
                    p.image(logo.id(), area(0., 10., 44., 44.), uv, C::WHITE);
                }
                let text_x = if self.logo.is_some() { 54. } else { 0. };
                label(text_x, 22., left, "Vana Client", 24., C::WHITE);
                label(text_x, 47., left, super::app_update::version(), 14., MUTE);
                if let Some((text, colour, fraction)) = self.app_update.badge(ctx) {
                    let r = area(text_x + 147., 11., 144., 43.);
                    let down = press(7, r);
                    let fill = if down { C::from_rgb(28, 65, 84) } else { C::from_rgb(14, 40, 57) };
                    p.rect(r, 9. * u, fill, Stroke::new(u, colour.gamma_multiply(0.75)), StrokeKind::Inside);
                    let at = r.left_center() + vec2(20., 0.) * u;
                    let ink = Stroke::new(1.6 * u, colour);
                    p.line_segment([at - vec2(0., 8.) * u, at + vec2(0., 3.) * u], ink);
                    p.line(vec![at - vec2(4., 1.) * u, at + vec2(0., 3.) * u, at + vec2(4., -1.) * u], ink);
                    p.line_segment([at + vec2(-7., 7.) * u, at + vec2(7., 7.) * u], ink);
                    p.text(
                        r.center() + vec2(12., 0.) * u,
                        Align2::CENTER_CENTER,
                        text,
                        FontId::proportional(14.5 * u),
                        colour,
                    );
                    if fraction > 0. {
                        let line = r.left_bottom() + vec2(9., -3.) * u;
                        p.line_segment(
                            [line, line + vec2((r.width() - 18. * u) * fraction, 0.)],
                            Stroke::new(2. * u, colour),
                        );
                    }
                }
                if press(8, area(text_x, 27., 136., 36.)) {
                    p.line_segment([point(text_x, 58.), point(text_x + 84., 58.)], Stroke::new(u, SKY));
                }
                let state = p.text(
                    point(w - 6., 33.),
                    right,
                    if ready { "Ready to play" } else { "Setup required" },
                    FontId::proportional(15. * u),
                    if ready { SKY } else { GOLD },
                );
                if ready {
                    status::ready_check(&p, state.left_center() - vec2(11., 0.) * u, 1.2 * u, SKY);
                }
                let big = w * 0.487;
                let small = (w - big - 28.) * 0.5;
                let hero = area(0., 65., big, 286.);
                let focus = press(0, hero);
                tile(&p, hero, self.art.as_ref(), 0, focus, u);
                let name = selected_name(cfg);
                let server = if name.starts_with("Choose") { cfg.server.as_str() } else { &name };
                let short: String = server.chars().take(30).collect();
                let title = if ready { &short } else { "Get started" };
                let size = (525. / title.chars().count().max(1) as f32).min(39.);
                label(24., 188., left, title, size, C::WHITE);
                label(25., 226., left, if ready { "Selected server" } else { "Choose a server to install" }, 17., MUTE);
                let button = area(24., 267., big - 48., 59.);
                p.rect_filled(button, 10. * u, if focus { GOLD } else { C::from_rgb(228, 181, 118) });
                p.text(
                    button.center(),
                    Align2::CENTER_CENTER,
                    if ready { "Play now" } else { "Choose server" },
                    FontId::proportional(21. * u),
                    C::from_rgb(24, 25, 37),
                );
                for (i, (title, sub)) in [
                    ("Servers", "Switch or add"),
                    ("Game files", "Install or update"),
                    ("Verify", "Check game files"),
                    ("Settings", "Playback and controls"),
                ]
                .iter()
                .enumerate()
                {
                    let x = big + 14. + (i % 2) as f32 * (small + 14.);
                    let y = 65. + (i / 2) as f32 * 150.;
                    let r = area(x, y, small, 136.);
                    tile(&p, r, self.art.as_ref(), i + 1, press(i + 1, r), u);
                    label(x + 14., y + 84., left, title, 21., C::WHITE);
                    label(x + 14., y + 112., left, sub, 13.5, MUTE);
                }
                let coffee = press(5, area(w - 170., 353., 170., 46.));
                label(w - 3., 376., right, "Support on Ko-fi", 14., if coffee { GOLD } else { MUTE });
                if !self.note.is_empty() {
                    label(2., 376., left, &self.note, 13., GOLD);
                }
            });
        if let Some(i) = clicked {
            if i == 6 {
                return self.back();
            }
            if matches!(i, 7 | 8) {
                self.go(Page::AppUpdate);
                return Action::Stay;
            }
            self.nav.row = i;
            match i {
                0 => return self.primary(cfg),
                1 => self.open_storage(Page::Home),
                2 => self.open_storage(Page::Library),
                3 => self.open_storage(Page::Verify),
                4 => self.go(Page::Preferences),
                5 => {
                    ctx.open_url(egui::OpenUrl::new_tab("https://ko-fi.com/K3K51TO6S1"));
                }
                _ => {}
            }
        }
        Action::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_version_opens_app_updates_before_game_setup_and_back_preserves_selection() {
        let ctx = egui::Context::default();
        let cfg = Config::default();
        let mut picker = Picker::dashboard(&cfg);
        let key = picker.chosen.key();
        let mut tap = |pos| {
            for pressed in [None, None, Some(true), Some(false)] {
                let mut events = vec![egui::Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: Default::default(),
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 400.))),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    assert!(matches!(picker.show(ui.ctx(), &cfg), Action::Stay));
                });
                out.textures_delta.clear();
            }
            (picker.title().to_owned(), picker.chosen.key())
        };
        assert_eq!(tap(pos2(100., 47.)), ("App update".to_owned(), key.clone()));
        assert_eq!(tap(pos2(59., 32.)), ("Vana Client".to_owned(), key));
    }

    #[test]
    fn launcher_marks_only_ready_games_with_a_check_before_the_status() {
        for size in [vec2(800., 400.), vec2(2340., 1080.)] {
            for ready in [false, true] {
                let ctx = egui::Context::default();
                let cfg = Config::default();
                let mut picker = Picker::dashboard(&cfg);
                let mut draw = || {
                    picker.ready_cache = Some((std::time::Instant::now(), ready));
                    let input = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    };
                    let mut frame = ctx.run_ui(input, |ui| {
                        picker.home(ui.ctx(), &cfg);
                    });
                    frame.textures_delta.clear();
                    frame.shapes
                };
                draw();
                let shapes = draw();
                let status = if ready { "Ready to play" } else { "Setup required" };
                let rect = shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == status => Some(t.visual_bounding_rect()),
                        _ => None,
                    })
                    .unwrap();
                let has_check = shapes.iter().any(|s| match &s.shape {
                    egui::Shape::Path(line) if line.points.len() == 3 => {
                        let [a, b, c] = [line.points[0], line.points[1], line.points[2]];
                        a.x < b.x
                            && b.x < c.x
                            && a.y < b.y
                            && b.y > c.y
                            && c.x < rect.left()
                            && rect.left() - c.x < rect.height()
                            && rect.y_range().contains(a.y)
                    }
                    _ => false,
                });
                assert_eq!(has_check, ready, "{status} at {size:?}");
            }
        }
    }

    #[test]
    fn launcher_logo_sits_next_to_the_title_and_keeps_support_visible() {
        for size in [vec2(800., 400.), vec2(2340., 1080.)] {
            let ctx = egui::Context::default();
            let cfg = Config::default();
            let mut picker = Picker::dashboard(&cfg);
            let mut draw = || {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                let mut frame = ctx.run_ui(input, |ui| {
                    picker.home(ui.ctx(), &cfg);
                });
                frame.textures_delta.clear();
                frame.shapes
            };
            draw();
            let shapes = draw();
            let label = |s: &str| {
                shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) if t.galley.text() == s => Some(t.visual_bounding_rect()),
                        _ => None,
                    })
                    .expect("launcher label")
            };
            let title = label("Vana Client");
            let version = label(&format!("v{}", env!("CARGO_PKG_VERSION")));
            assert!((version.left() - title.left()).abs() < 3. * size.y / 400.);
            assert!(version.top() > title.bottom() && version.bottom() < 65. * size.y / 400.);
            assert!(version.right() < label("Setup required").left());
            let support = label("Support on Ko-fi");
            let logo = shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Mesh(mesh)
                        if mesh.calc_bounds().right() <= title.left()
                            && mesh.calc_bounds().y_range().contains(title.center().y) =>
                    {
                        Some(mesh.calc_bounds())
                    }
                    _ => None,
                })
                .expect("app logo to the left of Vana Client");
            assert!((logo.width() - logo.height()).abs() < 0.5);
            assert!(logo.left() >= 0. && support.top() > title.bottom() && support.right() <= size.x);
        }
    }
}
