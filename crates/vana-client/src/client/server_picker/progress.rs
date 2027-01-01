//! One checklist across the base installer and the server-specific work.
use super::horizon::Step;
use super::*;
use crate::install::BaseStep;
use std::{
    collections::VecDeque,
    sync::{Mutex, atomic::Ordering, mpsc},
    time::{Duration, Instant},
};

const BASE: &[&str] =
    &["Download the FFXI installer", "Unpack the archive", "Install game files", "Update the base game"];
const CAT: &[&str] =
    &["Read CatsEyeXI file lists", "Check and reuse local files", "Download server changes", "Verify installation"];
const FULL: &[&str] = &[CAT[0], BASE[0], BASE[1], BASE[2], BASE[3], CAT[1], CAT[2], CAT[3]];
const ZIP: &[&str] = &["Download packages", "Install game files", "Verify installation", "Clean up"];
const DAT: &[&str] = &["Download server DATs", "Link shared files", "Apply server DATs", ZIP[2], ZIP[3]];
const DAT_WITH_BASE: &[&str] = &[BASE[0], BASE[1], BASE[2], BASE[3], DAT[0], DAT[1], DAT[2], DAT[3], DAT[4]];
const MINT: C = C::from_rgb(126, 232, 195);
const SHARE: &[&str] = &["Share Square Enix game files"];
const REMOVE: &[&str] = &["Remove game files"];

pub(super) struct Status {
    steps: &'static [&'static str],
    index: usize,
    package: usize,
    packages: usize,
    detail: String,
    done: u64,
    total: u64,
    bytes: bool,
    pub can_stop: bool,
}

impl Picker {
    pub(super) fn monitor(&self) -> Monitor {
        let host = match self.chosen.host.as_str() {
            HORIZON => HORIZON,
            horizon::DREAMS => horizon::DREAMS,
            distribution::CAT => distribution::CAT,
            overlay::PHOENIX => overlay::PHOENIX,
            overlay::SUPERNOVA => overlay::SUPERNOVA,
            _ => "",
        };
        Monitor { host, progress: self.progress.clone(), base: self.base.clone(), meter: self.meter.clone() }
    }

    pub(super) fn install_status(&self) -> Option<Status> {
        self.monitor().status()
    }
}

/// A running install owns the clock. No UI frames are needed while Android is paused.
pub(in crate::client) struct Monitor {
    host: &'static str,
    progress: Arc<horizon::Progress>,
    base: Option<Arc<crate::install::Progress>>,
    meter: Arc<Mutex<Meter>>,
}

impl Monitor {
    #[cfg(target_os = "android")]
    pub(in crate::client) fn base(base: Arc<crate::install::Progress>) -> Self {
        Self { host: "", progress: Default::default(), base: Some(base), meter: Default::default() }
    }

    #[cfg(target_os = "android")]
    pub(in crate::client) fn archive(progress: Arc<horizon::Progress>, official: bool) -> Self {
        Self { host: if official { HORIZON } else { "" }, progress, base: None, meter: Default::default() }
    }

    pub(in crate::client) fn spawn<T: Send + 'static>(
        self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> JoinHandle<T> {
        firstrun::spawn_install(move || {
            std::thread::scope(|scope| {
                let (finished, stop) = mpsc::channel::<()>();
                let clock = Instant::now();
                scope.spawn(move || {
                    loop {
                        if let Some((title, text, percent)) = self.tick(clock.elapsed().as_secs_f64()) {
                            #[cfg(target_os = "android")]
                            firstrun::notify_progress(&title, &text, percent);
                            #[cfg(not(target_os = "android"))]
                            let _ = (title, text, percent);
                        }
                        if !matches!(stop.recv_timeout(Duration::from_secs(1)), Err(mpsc::RecvTimeoutError::Timeout)) {
                            break;
                        }
                    }
                });
                let result = work();
                // Also dropped on unwind. The sampler exits before the foreground service stops.
                drop(finished);
                result
            })
        })
    }

    fn tick(&self, now: f64) -> Option<(String, String, i32)> {
        let step = self.status()?;
        let speed = self.meter.lock().unwrap().sample(&step, now);
        // Never expose custom hosts, local paths or filenames on the lock screen.
        let name = match self.host {
            _ if step.steps == SHARE || step.steps == REMOVE => "FFXI",
            HORIZON => "HorizonXI",
            horizon::DREAMS => "VanaDreams",
            distribution::CAT => "CatsEyeXI",
            overlay::PHOENIX => "Phoenix",
            overlay::SUPERNOVA => "Supernova",
            _ => "FFXI",
        };
        let title = format!("{name} · {}", step.label());
        let mut text = format!("Step {}/{}", step.index + 1, step.steps.len());
        let mut percent = -1;
        if step.total > 0 {
            percent = (100. * step.fraction()).floor() as i32;
            text.push_str(&format!(" · {percent}% · {}", step.count()));
            if !step.bytes {
                text.push_str(" files");
            }
            if let Some(v) = speed.filter(|v| *v > 0. && step.done < step.total) {
                text.push_str(&format!(" · {} left in step", duration((step.total - step.done) as f64 / v)));
            }
        }
        Some((title, text, percent))
    }

    fn status(&self) -> Option<Status> {
        let t = self.progress.transfer.lock().unwrap();
        let cat = self.host == distribution::CAT;
        let dat = overlay::preset(self.host).is_some();
        if t.step == Step::Idle {
            let p = self.base.as_ref()?;
            let step = p.step.lock().unwrap();
            let index = match *step {
                BaseStep::Download => 0,
                BaseStep::Unpack => 1,
                BaseStep::Install => 2,
                BaseStep::Update | BaseStep::Share => 3,
            };
            let mut detail = p.phase.lock().unwrap().clone();
            if detail.is_empty() {
                detail = "Checking saved files".into();
            }
            return Some(Status {
                steps: if cat {
                    FULL
                } else if dat {
                    DAT_WITH_BASE
                } else {
                    BASE
                },
                index: index + usize::from(cat),
                package: 0,
                packages: 1,
                detail,
                done: p.done.load(Ordering::Relaxed),
                total: p.total.load(Ordering::Relaxed),
                bytes: *step != BaseStep::Share,
                can_stop: false,
            });
        }
        let (steps, index) = match t.step {
            Step::Compare if dat => (DAT, 1),
            Step::Manifest | Step::Compare | Step::Changes | Step::Verify => {
                let i = match t.step {
                    Step::Manifest => 0,
                    Step::Compare => 1,
                    Step::Changes => 2,
                    _ => 3,
                };
                if self.base.is_some() && !self.progress.deferred_base.load(Ordering::Relaxed) {
                    (FULL, if i == 0 { 0 } else { 4 + i })
                } else {
                    (CAT, i)
                }
            }
            Step::Archive => (ZIP, 0),
            Step::Extract => (ZIP, 1),
            Step::Validate => (ZIP, 2),
            Step::Cleanup => (ZIP, 3),
            Step::ShareBase => (SHARE, 0),
            Step::Remove => (REMOVE, 0),
            Step::Idle | Step::Checking => return None,
        };
        let (steps, index) = if dat && (steps == ZIP || steps == DAT) {
            let index = index + usize::from(steps == ZIP && index > 0);
            if self.base.is_some() { (DAT_WITH_BASE, index + BASE.len()) } else { (DAT, index) }
        } else {
            (steps, index)
        };
        Some(Status {
            steps,
            index,
            package: t.package,
            packages: t.packages.max(1),
            detail: self.progress.message.lock().unwrap().clone(),
            done: t.done,
            total: t.total,
            bytes: t.step == Step::Archive,
            can_stop: !matches!(t.step, Step::Verify | Step::Validate | Step::Cleanup | Step::Remove),
        })
    }
}

impl Status {
    pub(super) fn label(&self) -> &'static str {
        self.steps[self.index]
    }
    fn fraction(&self) -> f32 {
        if self.total == 0 { 0. } else { (self.done as f32 / self.total as f32).min(1.) }
    }
    fn count(&self) -> String {
        if self.total == 0 {
            String::new()
        } else if self.bytes {
            let (scale, unit) = if self.total >= 1_000_000_000 {
                (1e9, "GB")
            } else if self.total >= 1_000_000 {
                (1e6, "MB")
            } else {
                (1e3, "KB")
            };
            format!("{:.1} / {:.1} {unit}", self.done as f64 / scale, self.total as f64 / scale)
        } else {
            format!("{} / {}", self.done, self.total)
        }
    }
    pub(super) fn draw(&self, ui: &mut Ui, u: f32) {
        let width = ui.available_width();
        let row = if self.steps.len() > 4 { 25. } else { 42. };
        let (area, _) =
            ui.allocate_exact_size(vec2(width, (row * self.steps.len() as f32 + 57.) * u), egui::Sense::hover());
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let mut y = area.top();
        for (i, name) in self.steps.iter().enumerate() {
            let current = i == self.index;
            let height = if current { 82. } else { row };
            let r = Rect::from_min_size(egui::pos2(area.left(), y), vec2(width, height * u));
            let at = r.left_top() + vec2(17., if current { 17. } else { height / 2. }) * u;
            let ink = if current {
                dashboard::SKY
            } else if i < self.index {
                MINT
            } else {
                C::from_rgb(135, 159, 183)
            };
            if current {
                p.rect(
                    r,
                    9. * u,
                    C::from_rgb(14, 41, 59),
                    Stroke::new(u, C::from_rgb(41, 112, 134)),
                    StrokeKind::Inside,
                );
            }
            if i < self.index {
                p.circle_filled(at, 8. * u, C::from_rgb(21, 61, 56));
                p.line(
                    vec![at + vec2(-4., 0.) * u, at + vec2(-1., 3.) * u, at + vec2(4., -3.) * u],
                    Stroke::new(1.6 * u, MINT),
                );
            } else {
                p.circle_stroke(at, 8.4 * u, Stroke::new(u, ink));
                p.text(at, Align2::CENTER_CENTER, (i + 1).to_string(), FontId::proportional(11.5 * u), ink);
            }
            p.text(
                at + vec2(19., 0.) * u,
                Align2::LEFT_CENTER,
                *name,
                FontId::proportional(if current { 16.5 * u } else { 14. * u }),
                if current { C::WHITE } else { dashboard::MUTE },
            );
            if current {
                let pc = if self.total > 0 { format!("{:.0}%", 100. * self.fraction()) } else { "".into() };
                p.text(
                    egui::pos2(r.right() - 14. * u, at.y),
                    Align2::RIGHT_CENTER,
                    pc,
                    FontId::proportional(15. * u),
                    dashboard::SKY,
                );
                let detail = if self.packages > 1 {
                    format!("Package {} of {}   •   {}", self.package + 1, self.packages, self.detail)
                } else {
                    self.detail.clone()
                };
                let mut line =
                    egui::text::LayoutJob::simple_singleline(detail, FontId::proportional(13. * u), dashboard::MUTE);
                line.wrap.max_width = width - 30. * u;
                line.wrap.max_rows = 1;
                p.galley(r.left_top() + vec2(15., 34.) * u, p.layout_job(line), dashboard::MUTE);
                let bar = Rect::from_min_size(r.left_top() + vec2(15., 62.) * u, vec2(width - 30. * u, 6. * u));
                p.rect_filled(bar, 3. * u, C::from_rgb(35, 65, 85));
                if self.total > 0 {
                    p.rect_filled(
                        Rect::from_min_size(bar.min, vec2(bar.width() * self.fraction(), bar.height())),
                        3. * u,
                        dashboard::SKY,
                    );
                } else {
                    let x = ui.ctx().input(|i| (i.time * 2.).sin() as f32 * 0.4 + 0.4);
                    p.rect_filled(
                        Rect::from_min_size(bar.min + vec2(bar.width() * x, 0.), vec2(bar.width() * 0.2, bar.height())),
                        3. * u,
                        dashboard::SKY,
                    );
                }
            }
            y += height * u;
        }
    }

    pub(super) fn header(&self, p: &egui::Painter, r: Rect, u: f32) {
        let n = self.steps.len();
        p.text(
            r.right_top(),
            Align2::RIGHT_CENTER,
            format!("Step {} of {n}", self.index + 1),
            FontId::proportional(15. * u),
            dashboard::GOLD,
        );
        let f = self.index as f32 + self.fraction();
        for i in 0..n {
            let w = (r.width() + 4. * u) / n as f32;
            let segment = Rect::from_min_size(r.left_bottom() + vec2(i as f32 * w, 0.), vec2(w - 4. * u, 4. * u));
            p.rect_filled(segment, 2. * u, C::from_rgb(39, 63, 85));
            let fill = (f - i as f32).clamp(0., 1.);
            if fill > 0. {
                p.rect_filled(
                    Rect::from_min_size(segment.min, vec2(segment.width() * fill, segment.height())),
                    2. * u,
                    if fill == 1. { MINT } else { dashboard::SKY },
                );
            }
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Meter {
    key: Option<(usize, u64, bool)>,
    samples: VecDeque<(f64, u64)>,
    elapsed: u64,
}

impl Meter {
    fn sample(&mut self, step: &Status, now: f64) -> Option<f64> {
        self.elapsed = now as u64;
        let key = (step.index, step.total, step.bytes);
        if self.key != Some(key) || self.samples.back().is_some_and(|&(time, _)| now < time) {
            self.samples.clear();
            self.key = Some(key);
        }
        if self.samples.back().is_none_or(|&(t, _)| now - t >= 0.9) {
            let done = self.samples.back().map_or(step.done, |&(_, prev)| step.done.max(prev));
            self.samples.push_back((now, done));
            if self.samples.len() > 25 {
                self.samples.pop_front();
            }
        }
        self.speed(step)
    }

    fn current(&self, step: &Status) -> bool {
        self.key == Some((step.index, step.total, step.bytes)) && step.total > 0
    }

    fn speed(&self, step: &Status) -> Option<f64> {
        let (t, n) = *self.samples.back()?;
        let (start, count) = self.samples[self.samples.len().saturating_sub(10)];
        (t - start >= 2. && self.current(step)).then(|| (n - count) as f64 / (t - start))
    }

    // Average three intervals per point. The ETA uses a longer window to avoid jumping.
    fn speeds(&self, step: &Status) -> Vec<f32> {
        if !self.current(step) {
            return Vec::new();
        }
        (1..self.samples.len())
            .map(|i| {
                let (a, x) = self.samples[i.saturating_sub(3)];
                let (b, y) = self.samples[i];
                ((y - x) as f64 / (b - a)) as f32
            })
            .collect()
    }

    pub(super) fn draw(&self, step: &Status, p: &egui::Painter, r: Rect, u: f32) {
        let speed = self.speed(step);
        let speeds = self.speeds(step);
        let eta = match speed {
            Some(v) if v > 0. => duration(step.total.saturating_sub(step.done) as f64 / v),
            Some(_) if step.steps == REMOVE => "Measuring…".into(),
            Some(_) => "Waiting for data".into(),
            None if step.total == 0 => "Calculating…".into(),
            None => "Measuring…".into(),
        };
        let unit = if step.bytes { "MB/s" } else { "files/s" };
        let rate = speeds
            .last()
            .copied()
            .map(|v| format!("{:.1} {unit}", if step.bytes { v / 1e6 } else { v }))
            .unwrap_or_else(|| format!("— {unit}"));
        let point = |x: f32, y: f32| r.min + vec2(x, y) * u;
        let w = r.width() / u;
        p.rect(
            r,
            12. * u,
            C::from_rgba_unmultiplied(6, 18, 31, 238),
            Stroke::new(u, C::from_rgb(66, 99, 127)),
            StrokeKind::Inside,
        );
        let text =
            |x, y, anchor, s: &str, size: f32, c| p.text(point(x, y), anchor, s, FontId::proportional(size * u), c);
        if step.steps == REMOVE {
            text(15., 20., Align2::LEFT_CENTER, "Time left", 13.5, dashboard::MUTE);
            let elapsed = format!("{}:{:02} elapsed", self.elapsed / 60, self.elapsed % 60);
            text(w - 15., 20., Align2::RIGHT_CENTER, &elapsed, 13.5, dashboard::MUTE);
        } else {
            text(15., 20., Align2::LEFT_CENTER, "Time left in this step", 13.5, dashboard::MUTE);
        }
        text(15., 48., Align2::LEFT_CENTER, &eta, 22., C::WHITE);
        let chart = Rect::from_min_max(point(15., 76.), point(w - 15., 129.));
        for y in [0., 0.5, 1.] {
            let at = chart.left_top() + vec2(0., chart.height() * y);
            p.line_segment([at, at + vec2(chart.width(), 0.)], Stroke::new(u, C::from_rgb(34, 58, 78)));
        }
        let peak = speeds.iter().copied().fold(1.0_f32, f32::max);
        if step.total > 0 && !speeds.is_empty() {
            let points: Vec<_> = speeds
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    egui::pos2(
                        chart.right() - chart.width() * (speeds.len() - 1 - i) as f32 / 23.,
                        chart.bottom() - v / peak * chart.height(),
                    )
                })
                .collect();
            let last = *points.last().unwrap();
            for line in points.windows(2) {
                let [a, b] = [line[0], line[1]];
                if a.y == chart.bottom() && b.y == chart.bottom() {
                    continue;
                }
                p.add(egui::Shape::convex_polygon(
                    vec![a, b, egui::pos2(b.x, chart.bottom()), egui::pos2(a.x, chart.bottom())],
                    C::from_rgba_unmultiplied(68, 202, 230, 43),
                    Stroke::NONE,
                ));
            }
            if points.len() > 1 {
                p.line(points, Stroke::new(1.8 * u, dashboard::SKY));
            }
            p.circle_filled(last, 2.8 * u, dashboard::SKY);
        }
        text(15., 151., Align2::LEFT_CENTER, &rate, 14.5, dashboard::SKY);
        text(w - 15., 151., Align2::RIGHT_CENTER, &step.count(), 13., dashboard::MUTE);
    }
}

fn duration(seconds: f64) -> String {
    let seconds = seconds.ceil() as u64;
    if seconds >= 3600 {
        format!("~{} hr {} min", seconds / 3600, seconds / 60 % 60)
    } else if seconds >= 60 {
        format!("~{} min {} sec", seconds / 60, seconds % 60)
    } else if seconds > 0 {
        format!("~{seconds} sec")
    } else {
        "Finishing…".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dat_install_shows_linking_before_counting_the_server_files() {
        for (host, files) in [(overlay::PHOENIX, 159), (overlay::SUPERNOVA, 7)] {
            let mut picker = Picker::new(&Config::default());
            picker.chosen = preset("Server", host);
            picker.enter(Page::Busy);
            for with_base in [false, true] {
                picker.base = with_base.then(Default::default);
                let monitor = picker.monitor();
                let offset = if with_base { BASE.len() } else { 0 };
                for (i, step) in
                    [Step::Archive, Step::Compare, Step::Extract, Step::Validate, Step::Cleanup].into_iter().enumerate()
                {
                    let total = if step == Step::Extract { files } else { 0 };
                    picker.progress.report(step, total / 2, total, String::new());
                    let status = monitor.status().unwrap();
                    assert_eq!(status.index, offset + i);
                    assert_eq!(status.steps[status.index], DAT[i]);
                    assert_eq!(status.total, total);
                }
            }
        }
    }

    #[test]
    fn removal_timer_tracks_files_and_never_offers_to_stop_mid_delete() {
        let mut picker = Picker::new(&Config::default());
        picker.chosen = preset("Phoenix", overlay::PHOENIX);
        picker.enter(Page::Busy);
        let monitor = picker.monitor();
        picker.progress.report(Step::Remove, 0, 0, "Counting files…".into());
        let (_, detail, percent) = monitor.tick(0.).unwrap();
        assert_eq!(percent, -1);
        assert!(!detail.contains("left"));
        for second in 0..=3 {
            picker.progress.report(Step::Remove, second * 10, 100, String::new());
            let (title, detail, percent) = monitor.tick(2. + second as f64).unwrap();
            assert_eq!(title, "FFXI · Remove game files");
            if second == 3 {
                assert_eq!(percent, 30);
                assert!(detail.contains("30 / 100 files") && detail.contains("~7 sec"), "{detail}");
            }
        }
        assert_eq!(picker.meter.lock().unwrap().elapsed, 5);
        assert!(!picker.install_status().unwrap().can_stop);
        let labels = super::super::tests::screen_text(&mut picker, &Config::default());
        for expected in ["Remove game files", "30%", "Time left", "~7 sec", "0:05 elapsed", "10.0 files/s", "30 / 100"]
        {
            assert!(labels.iter().any(|t| t == expected), "missing {expected} in {labels:?}");
        }
        assert!(!labels.iter().any(|t| t == "Stop" || t.contains("Download")));
        assert!(matches!(picker.back(), Action::Stay));
    }

    #[test]
    fn background_install_tracks_throughput_and_notification_without_frames() {
        let mut picker = Picker::new(&Config::default());
        picker.chosen = horizon_profile();
        picker.enter(Page::Busy);
        let monitor = picker.monitor();
        for second in 0..=20 {
            picker.progress.report(Step::Extract, second * 40, 1200, String::new());
            {
                let mut t = picker.progress.transfer.lock().unwrap();
                t.package = (second / 4) as usize;
                t.packages = 7;
            }
            let (title, text, percent) = monitor.tick(second as f64).unwrap();
            if second == 15 {
                assert!(title.contains("HorizonXI") && title.contains("Install game files"));
                assert!(text.contains("2/4") && text.contains("600 / 1200") && text.contains("~15 sec"), "{text}");
                assert_eq!(percent, 50);
            }
        }
        let step = picker.install_status().unwrap();
        let meter = picker.meter.lock().unwrap().clone();
        assert_eq!(meter.speeds(&step), vec![40.; 20]);
        assert_eq!(meter.speed(&step), Some(40.));
        // A real stall should still reach zero, with no render needed.
        for second in 21..=32 {
            monitor.tick(second as f64);
        }
        let meter = picker.meter.lock().unwrap().clone();
        assert_eq!(meter.speeds(&step).len(), 24);
        assert_eq!(meter.speed(&step), Some(0.));
        assert_eq!(meter.speeds(&step).last(), Some(&0.));
        picker.progress.report(Step::Validate, 0, 0, String::new());
        let (_, text, percent) = monitor.tick(33.).unwrap();
        assert!(text.contains("3/4"));
        picker.progress.report(Step::Cleanup, 0, 0, String::new());
        let (title, line, _) = monitor.tick(34.).unwrap();
        assert!(title.contains("Clean up") && line.contains("4/4"));
        assert!(!picker.install_status().unwrap().can_stop);
        assert_eq!(percent, -1);
        assert!(!text.contains("1200"));
        assert!(picker.meter.lock().unwrap().speeds(&step).is_empty());
    }

    #[test]
    fn estimates_only_the_current_step_and_keeps_history_across_app_switches() {
        let mut meter = Meter::default();
        let mut s = Status {
            steps: FULL,
            index: 5,
            package: 0,
            packages: 1,
            done: 0,
            total: 1000,
            detail: String::new(),
            bytes: false,
            can_stop: true,
        };
        assert_eq!(meter.sample(&s, 0.), None);
        s.done = 20;
        assert_eq!(meter.sample(&s, 2.), Some(10.));
        assert_eq!(duration(980. / 10.), "~1 min 38 sec");
        s.index = 6;
        s.done = 0;
        assert_eq!(meter.sample(&s, 3.), None);
        assert_eq!(meter.sample(&s, 6.), Some(0.));
        s.done = 120;
        assert_eq!(meter.sample(&s, 15.), Some(10.));
        s.package = 1;
        assert!(meter.sample(&s, 16.).is_some());
    }
}
