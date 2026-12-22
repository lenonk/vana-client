//! The modern UI (docs/modern-ui.md; Settings > Client > Interface): an egui layer over the world, drawn with the
//! modern asset pack (assets/modern) and the bundled fonts, switched on at run time. The retail windows it replaces
//! are not drawn while it is on; the rest of the retail UI stays.
//!
//! Each panel is an egui Area that a drag on its background moves (its contents keep their clicks), kept by character
//! as screen fractions. The chat window also resizes by its corner grip: more room for the lines, nothing scaled.

mod auction;
mod bluset;
mod borders;
mod charlnk;
mod chat;
mod chatsel;
mod chrome;
mod combat;
mod command;
mod config;
mod craft;
mod ctxmenu;
mod edit;
mod equip;
mod extras;
mod favs;
mod gametext;
mod gmwin;
mod hud;
mod hudmods;
mod inspect;
mod items;
mod journal;
mod keyboard;
mod kit;
mod lists;
mod lobby;
mod loot;
mod macros;
mod maze;
mod modmgr;
mod modwin;
mod neon;
mod padwin;
mod plain;
mod pupset;
mod regioninfo;
mod retail;
mod skin;
pub use modwin::Click as ModClick;
mod minor;
mod modes;
mod paint;
mod pending;
pub mod plates;
mod points;
mod rows;
mod search;
pub use search::SEARCH_LISTS;
mod post;
mod shop;
pub mod shot;
mod social;
mod status;
mod storage;
mod tabs;
mod theme;

/// The pack's names for mods (lua/skin.rs).
pub(in crate::client) mod pack {
    pub fn sprites() -> &'static std::collections::BTreeMap<String, [f32; 2]> {
        super::theme::pack_sprites()
    }
    pub fn colours() -> &'static Vec<String> {
        super::theme::pack_colours()
    }
    pub fn frames() -> &'static Vec<(String, f32, f32)> {
        super::theme::pack_frames()
    }
}
mod topbar;

use super::World;
use super::game_ui::GameUi;
pub use command::{BarFocus, CmdMenu, bar_focus, key as command_key};
pub use config::find_open as config_find_open;
pub use config::{
    find_events as config_find_events, finding as config_finding, key as config_key, lobby_key as lobby_config_key,
    lobby_settings as lobby_config_settings,
};
use egui::{Color32, Context, FontFamily, FontId, Id, LayerId, Order, Pos2, Rect, Sense, Shape, Ui, Vec2, pos2, vec2};
pub use gmwin::{events as gm_events, takes_keys as gm_takes_keys};
pub use journal::key as journal_key;
pub use lists::key as magic_key;
pub use macros::key as macro_key;
pub use modmgr::{ModMgr, events as mods_events, open as open_mods, takes_keys as mods_takes_keys};
pub use padwin::{events as pad_events, takes_keys as pad_takes_keys};
pub use retail::Source as RetroSource;
pub use skin::{Skin, of as skin_of};
pub use status::key as status_key;
pub use storage::key as storage_key;
use theme::{Art, LABEL, NAME, STRONG};
pub use theme::{Theme, names as theme_names, sprite_pixels};

pub use crate::config::{ModernAnchor as Anchor, ModernLayout as Layout, ModernPlace as Place};
use std::collections::HashMap;

/// The modern Wide Scan list's filtered rows depend on: the rows' build, the origin, the area, the kinds, the text.
type ScanViewKey = (Option<(u64, usize, u16)>, (f32, f32), Option<(f32, f32, f32)>, u8, String);

pub struct Modern {
    pub theme: Theme,
    /// The theme last asked for (config modern_theme).
    theme_want: String,
    /// How many times a theme was read (GameUi::skin_reread follows it).
    theme_read: u64,
    /// The theme's problems are in the chat log (once a theme is read, in the world).
    theme_told: bool,
    /// egui's time this frame (the chrome's light and pulse), and each panel's first and last frame shown (open
    /// animations).
    now: std::cell::Cell<f64>,
    appear: std::cell::RefCell<HashMap<String, (f64, u64)>>,
    /// The layout editor's drag and switches (edit.rs).
    edit: std::cell::RefCell<edit::State>,
    /// Tab groups: the members drawn last frame and this frame by host, the tab picked, and each tab's rect this frame.
    tabs_seen: std::cell::RefCell<HashMap<String, Vec<String>>>,
    /// VR: each panel's layer this frame, by panel id (render/vrui.rs takes the UI apart by them).
    pub vr_layers: std::cell::RefCell<HashMap<egui::LayerId, String>>,
    tabs_now: std::cell::RefCell<HashMap<String, Vec<String>>>,
    /// The member each group drew this frame.
    tabs_drawn: std::cell::RefCell<HashMap<String, String>>,
    /// The editor's outlines of closed panels in `rects`: gone once it ends (no panel stands on one then).
    outlined: std::cell::RefCell<std::collections::HashSet<String>>,
    tab_pick: std::cell::RefCell<HashMap<String, String>>,
    tab_rects: std::cell::RefCell<Vec<(String, String, Rect)>>,
    /// Each mod HUD group's rect this frame ("hud:<mod>:<window>"), outlined by the layout editor.
    hud_groups: std::cell::RefCell<HashMap<String, Rect>>,
    /// When the theme's files were last checked for edits.
    theme_checked: std::time::Instant,
    art: Art,
    /// The chat window's tab and whether its settings are open.
    chat_tab: std::cell::Cell<u8>,
    chat_settings: std::cell::Cell<bool>,
    /// Where each chat tab was last seen (the log's length then; chat.rs unread).
    chat_seen: std::cell::RefCell<[Option<usize>; 11]>,
    /// The login form's text size (lobby.rs), for the lobby's popups.
    lobby_text: std::cell::Cell<f32>,
    /// The windows' background opacity (config `modern_opacity`).
    opacity: std::cell::Cell<f32>,
    /// The panel a drag has really moved (show): a press alone moves nothing.
    dragging: std::cell::RefCell<Option<String>>,
    /// How menu rows look (rows.rs), and window borders (borders.rs).
    row_style: std::cell::Cell<rows::Style>,
    border_style: std::cell::Cell<borders::Style>,
    /// The game's window frame and hand for the Retro chrome (retail.rs), uploaded when a theme draws with them.
    retro: std::cell::RefCell<Option<retail::Art>>,
    /// The running mods' windows this frame (None offscreen or with no mod window hosting a tab group): a tab group
    /// hosted by one no longer there parts.
    mod_keys: std::cell::RefCell<Option<std::collections::HashSet<String>>>,
    /// Textures made from game files and mods (icons, maps, mod images), with when each was last drawn (egui's
    /// time): one unseen for IMAGE_KEEP seconds goes (Modern::texture).
    images: std::cell::RefCell<std::collections::HashMap<String, (Option<egui::TextureHandle>, f64)>>,
    images_pruned: std::cell::Cell<f64>,
    /// The full log's find: its key (the log's span and edits, the text, the tab) and the lines it found.
    log_found: std::cell::RefCell<Option<((usize, usize, u64, String, u8, bool), std::rc::Rc<Vec<usize>>)>>,
    /// Status tooltips' name and description by (status id, small set), read once (hud.rs).
    pub status_tips: std::cell::RefCell<HashMap<(u16, bool), std::rc::Rc<(String, String)>>>,
    /// Macro lines and the spell or ability each names (textcmd::line_action), for greying the macro keys.
    macro_acts: std::cell::RefCell<HashMap<String, Option<(super::magic::Kind, u16)>>>,
    /// The grid text ("(E-8)") and when it was made: rebuilt every half second, as retail's every 30 ticks.
    grid: std::cell::RefCell<(Option<std::time::Instant>, String)>,
    marquee: std::cell::RefCell<topbar::Marquee>,
    /// Last frame's panel rects (what docked panels sit on before their target draws), a panel being moved or resized
    /// (the chat window then shows its full room, something to dock on), and the chat window's rect and fade for the
    /// game's stacked windows.
    rects: std::cell::RefCell<HashMap<String, Rect>>,
    arranging: std::cell::Cell<bool>,
    chat_edge: std::cell::Cell<Option<(Rect, bool)>>,
    zoom: f32,
    /// When the Wide Scan tab last asked for a list (retail asks only as the map opens; the tab keeps it fresh).
    scan_at: std::cell::Cell<Option<std::time::Instant>>,
    /// The last complete Wide Scan list (shown while the next one streams in, then swapped at once) and where it was
    /// asked from; the row picked (its options open, ringed on the minimap); Narrow down range: waiting for a click on
    /// the minimap, then the area kept (world x, z, radius).
    scan_rows: std::cell::RefCell<Vec<(super::widescan::Entry, String)>>,
    /// What `scan_rows` was built from (scan generation, names, our index), and the filtered view drawn from it.
    scan_built: std::cell::Cell<Option<(u64, usize, u16)>>,
    scan_view: std::cell::RefCell<Option<(ScanViewKey, std::rc::Rc<Vec<(super::widescan::Entry, String)>>)>>,
    scan_origin: std::cell::Cell<(f32, f32)>,
    scan_pick: std::cell::Cell<Option<u16>>,
    scan_picking: std::cell::Cell<bool>,
    scan_area: std::cell::Cell<Option<(f32, f32, f32)>>,
    /// Captions read from the game's name sprites (skills, jobs, ranks), by library and index.
    captions: std::cell::RefCell<HashMap<(String, usize), Option<String>>>,
    /// The full log's wheel, in rows not yet scrolled.
    wheel: std::cell::Cell<f32>,
    /// Where charlnk opens (beside the full log at the clicked line).
    charlnk_at: std::cell::Cell<Option<Pos2>>,
    /// The Status page's currencies: only those held.
    held_only: std::cell::Cell<bool>,
    /// The Journal's tab and cursor last drawn (a moved cursor is scrolled into view), and the quest list's line of
    /// each quest (headings between them).
    journal_seen: std::cell::Cell<(u8, usize)>,
    journal_rows: std::cell::RefCell<Vec<usize>>,
    /// egui's text styles enlarged (put back when the layer goes off).
    styled: bool,
    /// The mods' look (ui.skin) as last applied, and the panels drawn scaled (their layers' transforms).
    skin_ver: std::cell::Cell<u64>,
    scaled: std::cell::RefCell<std::collections::HashSet<String>>,
    /// Where the panels a mod hid would stand this frame (their last size), for mods that replace them, and each
    /// panel's size as last drawn.
    ghosts: std::cell::RefCell<HashMap<String, Rect>>,
    sizes: std::cell::RefCell<HashMap<String, Vec2>>,
    /// An edge window's heading dragged (or let go) this frame.
    edge_grip: std::cell::Cell<Option<extras::EdgeDrag>>,
    /// The edge window being dragged and where the pointer holds it (its ghost follows the pointer).
    edge_ghost: std::cell::RefCell<Option<(String, Vec2)>>,
    /// The windows that may be held by a screen edge (extras.rs edge_window).
    drawers: std::cell::RefCell<std::collections::HashSet<String>>,
    /// The mods' windows' titles by panel id, for their tabs.
    titles: std::cell::RefCell<HashMap<String, String>>,
    /// The top bar this frame: the span its boxes take and how far faded in (the top edge's windows sit under it).
    top_bar: std::cell::Cell<Option<(Rect, f32)>>,
    /// The skillchain helper's chains shown with all their ways.
    /// Each keyboard list's cursor last frame (`moved`).
    cursors: std::cell::RefCell<HashMap<&'static str, usize>>,
    /// The chat window's mouse selection (chatsel.rs): over the lines and its text this frame, the chat line's caret /
    /// anchor asked, whether the line has a selection, and the right-click menu and its pick.
    log_sel: std::cell::RefCell<Option<chatsel::LogSel>>,
    log_text: std::cell::RefCell<Option<String>>,
    line_req: std::cell::Cell<Option<(usize, Option<usize>)>>,
    line_sel: std::cell::Cell<bool>,
    /// The chat line's caret this frame, for an IME's candidate window.
    pub ime_caret: std::cell::Cell<Option<egui::Rect>>,
    chat_menu: std::cell::RefCell<Option<chatsel::Menu>>,
    chat_act: std::cell::RefCell<Option<chatsel::Act>>,
    /// The open right-click menu on an item, a party row or an actor (ctxmenu.rs).
    ctx_menu: std::cell::RefCell<Option<ctxmenu::Menu>>,
    /// The retail windows drawn this frame: the edge windows give way to them (they draw under every panel).
    retail: std::cell::RefCell<Vec<Rect>>,
    /// A place changed during a drag: saved once the pointer is let go.
    dirty: bool,
    /// When we were last engaged (modes.rs holds Combat a little after).
    engaged_at: std::cell::Cell<Option<std::time::Instant>>,
    /// The display key drawn at and since when (a display shown the template for a while keeps it).
    display: Option<(String, std::time::Instant)>,
    /// The last name note broken (`name_lines`): the name, its room, the lines.
    name_split: std::cell::RefCell<Option<(String, u32, Vec<String>)>>,
}

impl Modern {
    pub fn new(ctx: &Context) -> Self {
        let theme = Theme::load();
        theme::install_fonts(ctx, &theme);
        let look = theme.look;
        Self {
            theme,
            theme_want: String::new(),
            theme_read: 0,
            theme_told: false,
            now: Default::default(),
            appear: Default::default(),
            edit: Default::default(),
            tabs_seen: Default::default(),
            vr_layers: Default::default(),
            tabs_now: Default::default(),
            tabs_drawn: Default::default(),
            outlined: Default::default(),
            tab_pick: Default::default(),
            tab_rects: Default::default(),
            hud_groups: Default::default(),
            theme_checked: std::time::Instant::now(),
            art: Art::load(ctx),
            chat_tab: Default::default(),
            chat_settings: Default::default(),
            chat_seen: Default::default(),
            dragging: Default::default(),
            lobby_text: Default::default(),
            opacity: std::cell::Cell::new(0.85),
            row_style: std::cell::Cell::new(look.rows),
            border_style: std::cell::Cell::new(look.frame),
            retro: Default::default(),
            mod_keys: Default::default(),
            images: Default::default(),
            images_pruned: Default::default(),
            log_found: Default::default(),
            status_tips: Default::default(),
            macro_acts: Default::default(),
            grid: Default::default(),
            marquee: Default::default(),
            scan_at: Default::default(),
            scan_rows: Default::default(),
            scan_built: Default::default(),
            scan_view: Default::default(),
            scan_origin: Default::default(),
            scan_pick: Default::default(),
            scan_picking: Default::default(),
            scan_area: Default::default(),
            rects: Default::default(),
            arranging: Default::default(),
            chat_edge: Default::default(),
            zoom: 0.0,
            captions: Default::default(),
            held_only: Default::default(),
            wheel: Default::default(),
            charlnk_at: Default::default(),
            journal_seen: Default::default(),
            journal_rows: Default::default(),
            styled: false,
            skin_ver: Default::default(),
            scaled: Default::default(),
            ghosts: Default::default(),
            sizes: Default::default(),
            retail: Default::default(),
            edge_grip: Default::default(),
            edge_ghost: Default::default(),
            drawers: Default::default(),
            titles: Default::default(),
            top_bar: Default::default(),
            cursors: Default::default(),
            log_sel: Default::default(),
            log_text: Default::default(),
            line_req: Default::default(),
            line_sel: Default::default(),
            ime_caret: Default::default(),
            chat_menu: Default::default(),
            chat_act: Default::default(),
            ctx_menu: Default::default(),
            dirty: false,
            engaged_at: Default::default(),
            display: None,
            name_split: Default::default(),
        }
    }

    /// A new frame for the tab groups: last frame's members kept, this frame's started.
    fn new_frame(&self) {
        *self.tabs_seen.borrow_mut() = std::mem::take(&mut *self.tabs_now.borrow_mut());
        self.tabs_drawn.borrow_mut().clear();
        self.tab_rects.borrow_mut().clear();
        self.vr_layers.borrow_mut().clear();
    }

    /// A tab group that drew nothing (its shown member closed, the members that came before it passed over) keeps last
    /// frame's rect, and egui runs the pass again: the group's members are then the ones that came, so one shows.
    fn hold_blank_groups(&self, ctx: &Context, this: &mut HashMap<String, Rect>) {
        for host in self.tabs_now.borrow().keys().filter(|h| !self.tabs_drawn.borrow().contains_key(*h)) {
            if let Some(r) = self.rects.borrow().get(host).copied() {
                this.entry(host.clone()).or_insert(r);
                ctx.request_discard("a tab group's shown member closed");
                ctx.request_repaint();
            }
        }
    }

    /// Switches to theme `name` (fonts, sprites, chrome), keeping the mods' colours.
    pub fn set_theme(&mut self, ctx: &Context, name: &str) {
        let mut t = Theme::named(name);
        let fonts = theme::install_fonts(ctx, &t);
        let sprites = self.art.set_theme_sprites(ctx, &t.sprites);
        t.problems.extend(fonts.into_iter().chain(sprites));
        self.theme_told = false;
        self.row_style.set(t.look.rows);
        self.border_style.set(t.look.frame);
        t.carry_skin(&self.theme);
        log::info!("modern UI theme: {}", t.name);
        self.theme = t;
        self.theme_want = name.to_string();
        self.theme_read += 1;
        self.styled = false;
    }

    /// A mod window's title for its tab (kept until it changes: no copy a frame).
    fn set_title(&self, id: &str, title: &str) {
        let mut t = self.titles.borrow_mut();
        if t.get(id).is_none_or(|old| old != title) {
            t.insert(id.to_string(), title.to_string());
        }
    }

    /// How many times a theme was read: the game windows' skin is made again when it changes.
    pub fn theme_read(&self) -> u64 {
        self.theme_read
    }

    /// The config's theme, or the current one's files edited: switched or read again.
    fn follow_theme(&mut self, ctx: &Context, want: &str) {
        let stale = self.theme_checked.elapsed().as_secs_f32() >= 1.0 && {
            self.theme_checked = std::time::Instant::now();
            // Edited, or the theme asked for come to the themes folder since (it stood in for the root theme).
            let found = || theme::names().iter().any(|n| n.eq_ignore_ascii_case(want));
            self.theme.stale() || (!self.theme.name.eq_ignore_ascii_case(want) && found())
        };
        if want != self.theme_want || stale {
            self.set_theme(ctx, want);
        }
    }

    /// The windows' background opacity from the config (Settings' Panel Opacity).
    pub fn set_opacity(&self, o: f32) {
        self.opacity.set(o.clamp(0.1, 1.0));
    }

    /// egui's widgets (scroll bars, the few plain labels) in the theme's colours, set once per theme.
    fn style_egui(&mut self, ctx: &Context) {
        // egui's text (tooltips, the few labels without a size) a little larger than its defaults.
        if !self.styled {
            let (bronze, gold, track) =
                (self.theme.color("bronze"), self.theme.color("gold"), self.theme.color("charcoal"));
            ctx.all_styles_mut(|s| {
                use egui::TextStyle as T;
                for (t, size) in [(T::Body, 14.5), (T::Button, 14.5), (T::Small, 12.5), (T::Monospace, 14.0)] {
                    if let Some(f) = s.text_styles.get_mut(&t) {
                        f.size = size;
                    }
                }
                // Scroll bars always shown where a list is longer than its room (egui's float hidden until hovered),
                // in the pack's colours.
                s.spacing.scroll = egui::style::ScrollStyle {
                    bar_width: 8.0,
                    handle_min_length: 24.0,
                    foreground_color: false,
                    ..egui::style::ScrollStyle::solid()
                };
                s.visuals.widgets.inactive.bg_fill = bronze;
                s.visuals.widgets.hovered.bg_fill = gold;
                s.visuals.widgets.active.bg_fill = gold;
                s.visuals.extreme_bg_color = track;
            });
            self.styled = true;
        }
    }

    /// The configured theme, egui's style by it and its game art, outside the world too: every lobby window follows
    /// it (the world's frame follows it again in `ui`). The clock the windows open by moves on here, every frame.
    pub fn follow_config_theme(&mut self, ctx: &Context, want: &str, gu: Option<&GameUi>) {
        self.now.set(ctx.input(|i| i.time));
        self.follow_theme(ctx, want);
        self.style_egui(ctx);
        if let Some(gu) = gu {
            self.follow_retail(ctx, gu);
        }
    }

    /// The game's art for a theme drawn with the Retro chrome, uploaded once per window style.
    fn follow_retail(&self, ctx: &Context, gu: &GameUi) {
        let l = self.theme.look;
        let retro =
            l.frame == borders::Style::Retail || l.rows == rows::Style::Retail || l.controls == theme::Chrome::Retail;
        if !retro {
            return;
        }
        if let Some(src) = gu.retro_art(l.window) {
            retail::follow(ctx, &mut self.retro.borrow_mut(), l.window, src);
        }
    }

    /// A window background colour at the set opacity.
    pub(super) fn bg(&self, c: egui::Color32) -> egui::Color32 {
        c.gamma_multiply(self.opacity.get())
    }

    /// One frame: egui's zoom for the window height, the panels. True when the config (the layout, the chat font) is
    /// to be saved.
    pub fn ui(
        &mut self,
        ctx: &Context,
        gu: &GameUi,
        w: &mut World,
        window: [u32; 2],
        cfg: &mut crate::config::Config,
    ) -> bool {
        self.follow_theme(ctx, &cfg.modern_theme);
        self.follow_retail(ctx, gu);
        self.now.set(ctx.input(|i| i.time));
        self.new_frame();
        let zoom = self.theme.zoom(window[1] as f32, cfg.modern_scale);
        if (zoom - self.zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
            self.zoom = zoom;
        }
        // The mods' look (ui.skin), rebuilt when it changes.
        if let Some(s) = w.lua.skin_since(self.skin_ver.get()) {
            self.skin_ver.set(s.ver);
            let c = |c: [u8; 4]| egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
            self.theme.set_skin(s.colours.iter().filter_map(|(k, v)| v.last().map(|e| (k.clone(), c(e.1)))).collect());
            let sprites: Vec<_> = s
                .sprites
                .iter()
                .filter_map(|(k, v)| v.last().map(|e| (k.clone(), (e.1.key.clone(), e.1.img.clone()))))
                .collect();
            let frames: Vec<_> = s
                .frames
                .iter()
                .filter_map(|(k, v)| {
                    v.last().map(|e| {
                        (
                            k.clone(),
                            e.1.border.as_ref().map(|b| (b.key.clone(), b.img.clone())),
                            e.1.top.map(c),
                            e.1.bottom.map(c),
                        )
                    })
                })
                .collect();
            self.art.set_skin(ctx, &sprites, &frames);
            // egui's widget colours come from the palette.
            self.styled = false;
        }
        self.style_egui(ctx);
        // The game's keys are not egui's: Tab (targeting) must not walk egui's focus onto a widget for Enter or Space
        // (talking, a door) to press it (a chat tab switched by itself). Nothing here keeps the keyboard focus.
        ctx.memory_mut(|mem| {
            if let Some(id) = mem.focused() {
                mem.surrender_focus(id);
            }
        });
        *self.retail.borrow_mut() =
            w.retail_frames.iter().map(|r| Rect::from_min_size(pos2(r[0], r[1]), vec2(r[2], r[3]))).collect();
        pointers(self, ctx, w);
        // What was wrong in the theme, where the player sees it.
        if !std::mem::replace(&mut self.theme_told, true) {
            for p in &self.theme.problems {
                w.chat.push(format!("Theme {p}"));
            }
        }
        let focus = focus_panel(w);
        let mode = modes::current(w, &self.engaged_at, focus);
        let mod_windows = w.lua.mode_windows();
        let vis = modes::visibility(ctx, &cfg.modern_modes, mode, &mod_windows);
        // The layout editor shows what the mode hides, or what its Show list's mode shows; each element's mode buttons
        // say where it shows.
        let vis = if w.ui_edit && w.modern {
            let only = self.edit.borrow().only;
            let on = |k: &str| only.is_none_or(|o| modes::shows(&cfg.modern_modes, o, k));
            let mut v: HashMap<String, f32> =
                vis.into_keys().map(|k| (k.clone(), if on(&k) { 1.0 } else { 0.0 })).collect();
            for (k, md) in edit::OPENS_IN {
                v.insert(k.to_string(), if only.is_none_or(|o| o == md) { 1.0 } else { 0.0 });
            }
            v
        } else {
            vis
        };
        // The Lua mods' HUD elements, under every panel, as the modern layer draws its elements (each HUD window faded by
        // the mode as a panel is).
        hudmods::draw(self, ctx, gu, w, &vis);
        self.prune_images(ctx);
        // Places per display: this window size and UI scale's layout, else the character's last one (the
        // template); a change saves both. A display shown the template for 2 s keeps it as its layout, so a change on
        // another display doesn't move its panels; sizes passed through while resizing store nothing.
        let key = display_key(&w.name, window, cfg.modern_scale);
        let steady = match &self.display {
            Some((k, since)) if *k == key => since.elapsed().as_secs_f32() >= 2.0,
            _ => {
                self.display = Some((key.clone(), std::time::Instant::now()));
                false
            }
        };
        let own = cfg.modern_places.remove(&key);
        let had_own = own.is_some();
        let mut layout = own.or_else(|| cfg.modern_places.get(&w.name).cloned()).unwrap_or_default();
        if !(w.ui_edit && w.modern) {
            let mut rects = self.rects.borrow_mut();
            for k in self.outlined.borrow_mut().drain() {
                rects.remove(&k);
            }
        }
        // The running mods' windows, only while a mod window hosts a tab group.
        let mod_tabs = layout.values().any(|p| p.tab.as_deref().is_some_and(|h| h.starts_with("mod:")));
        *self.mod_keys.borrow_mut() = mod_tabs.then(|| w.lua.window_keys());
        let mut changed = false;
        let mut p = Panels {
            m: self,
            ctx,
            gu: Some(gu),
            layout: &mut layout,
            vis,
            changed: &mut changed,
            chat_font: &mut cfg.modern_chat_font,
            battle_in_all: &mut cfg.modern_battle_in_all,
            condense: &mut cfg.modern_condense,
            chat_hidden: &mut cfg.modern_chat_hidden,
            folded: &mut cfg.modern_folded,
            scan_kinds: &mut cfg.modern_scan_kinds,
            this: HashMap::new(),
            rooms: HashMap::new(),
            retail: HashMap::new(),
            focus,
            hidden: modern_hidden(w),
            placed: w.lua.placed(),
            opacity: w.lua.window_opacities(&w.window_opacity),
            editing: w.ui_edit && w.modern,
            fixed: Default::default(),
            edges: Default::default(),
        };
        // The top bar first: the windows on the top edge stand under it.
        topbar::draw(&mut p, &w.hud_top.view);
        // The chat window first: what sits on it places by this frame's height.
        self.chat_edge.set(None);
        chat::panel(&mut p, w);
        extras::draw(&mut p, w);
        hud::draw(&mut p, w);
        favs::draw(&mut p, w);
        command::draw(&mut p, w);
        combat::draw(&mut p, w);
        lists::draw(&mut p, w);
        items::draw(&mut p, w);
        equip::draw(&mut p, w);
        config::draw(&mut p, w);
        gmwin::draw(&mut p, w);
        padwin::draw(&mut p, w);
        modmgr::draw(&mut p, w);
        modwin::draw(&mut p, w);
        // A mod HUD element's tooltip, unless a panel is over it.
        if let Some((title, text, icon, _)) = w.lua.hud_tip()
            && let Some(at) = ctx.input(|i| i.pointer.hover_pos())
            && ctx.layer_id_at(at).is_none_or(|l| l.order == Order::Background)
        {
            match icon {
                Some(i) => modwin::icon_tip(self, ctx, Some(gu), Some(&*w), at, Some(i), &title, &text),
                None => self.tip_at(ctx, at, &title, &text),
            }
        }
        status::draw(&mut p, w);
        points::draw(&mut p, w);
        journal::draw(&mut p, w);
        social::draw(&mut p, w);
        regioninfo::draw(&mut p, w);
        craft::draw(&mut p, w);
        macros::draw(&mut p, w);
        storage::draw(&mut p, w);
        loot::draw(&mut p, w);
        shop::draw(&mut p, w);
        auction::draw(&mut p, w);
        post::draw(&mut p, w);
        inspect::draw(&mut p, w);
        inspect::dress(&mut p, w);
        minor::draw(&mut p, w);
        bluset::draw(&mut p, w);
        pupset::draw(&mut p, w);
        maze::draw(&mut p, w);
        // The game's windows that stack on the log (a dialogue's choices ...) go on top of what rides on the chat
        // window (the location panel, the combat window), as retail's stack over its compass and action menu.
        if let Some((r, faded)) = self.chat_edge.get() {
            let riders =
                p.this.iter().filter(|(id, _)| id.as_str() != "chat" && p.rests_on(id, "chat")).map(|(_, r)| r.min.y);
            let top = riders.chain((!faded).then_some(r.min.y)).reduce(f32::min);
            if let Some(t) = top {
                self.chat_edge.set(Some((Rect::from_min_max(pos2(r.min.x, t), r.max), false)));
            }
        }
        ko(&mut p, w);
        confirm(&mut p, w);
        choice(&mut p, w);
        gm_prompt(&mut p, w);
        charlnk::draw(&mut p, w);
        mogdoor(&mut p, w);
        event_input(&mut p, w);
        if modes::editor(&mut p, &mut w.uimodes_open, &mut cfg.modern_modes, mode, &mod_windows) {
            *p.changed = true;
        }
        let abouts = if p.editing { w.lua.descriptions() } else { Vec::new() };
        // The mods' windows not open, outlined in the editor as the built-in ones are (not the popups and prompts, nor
        // those standing in for a built-in panel, which draw theirs).
        let shut: Vec<(String, String, f32)> = if p.editing {
            w.lua
                .windows_where(|x| !x.open && !x.popup && !x.modal && x.anchor.is_none() && x.panel.is_none())
                .into_iter()
                .map(|(mod_id, x)| {
                    let label = if x.title.is_empty() { x.id.clone() } else { x.title.clone() };
                    let width = if x.width > 0.0 {
                        x.width
                    } else if x.edge {
                        extras::WIDTH
                    } else {
                        360.0
                    };
                    (format!("mod:{mod_id}:{}", x.id), label, width)
                })
                .collect()
        } else {
            Vec::new()
        };
        let (pressed, modes_changed) =
            edit::draw(&mut p, &mut w.ui_edit, &mut cfg.modern_modes, mode, &mod_windows, &abouts, &shut);
        if pressed {
            w.sounds.push(crate::audio::Ui::Select as u32);
        }
        if modes_changed {
            *p.changed = true;
        }
        ctxmenu::draw(self, ctx, w);
        w.ctx_menu_open = self.ctx_menu.borrow().is_some() || self.chat_menu.borrow().is_some();
        keyboard::draw(&mut p, w);
        let mut this = std::mem::take(&mut p.this);
        self.hold_blank_groups(ctx, &mut this);
        // Where each panel is, for mods (ui.native.rect, HUD anchors), in window pixels: not the editor's outlines of
        // closed ones, nor its window.
        let outlined = self.edit.borrow().outlines().clone();
        let ppp = ctx.pixels_per_point();
        let px = |r: &Rect| [r.min.x * ppp, r.min.y * ppp, r.width() * ppp, r.height() * ppp];
        let ghosts = std::mem::take(&mut *self.ghosts.borrow_mut());
        let rooms = std::mem::take(&mut p.rooms);
        w.lua.set_native_rects(
            this.iter()
                .filter(|(k, _)| !outlined.contains(*k) && k.as_str() != edit::EDITOR)
                .map(|(k, r)| (k.clone(), px(r)))
                .collect(),
            ghosts.iter().map(|(k, r)| (k.clone(), px(r))).collect(),
        );
        w.lua.set_native_rooms(rooms.iter().map(|(k, r)| (k.clone(), px(r))).collect());
        *self.rects.borrow_mut() = this;
        *self.outlined.borrow_mut() = outlined;
        if changed {
            cfg.modern_places.insert(w.name.clone(), layout.clone());
        }
        let freeze = !had_own && !changed && steady && cfg.modern_places.contains_key(&w.name);
        if had_own || changed || freeze {
            cfg.modern_places.insert(key, layout);
        }
        self.dirty |= freeze;
        // The chat settings act at once (the world reads it as lines print).
        w.condense = cfg.modern_condense;
        w.chat.set_fold(cfg.modern_condense);
        self.dirty |= changed;
        let save = self.dirty && !ctx.input(|i| i.pointer.any_down());
        if save {
            self.dirty = false;
        }
        save
    }

    /// The chat window's rect this frame and whether it is fading (then only its bottom edge counts).
    pub fn chat_rect(&self) -> Option<(Rect, bool)> {
        self.chat_edge.get()
    }
}

/// The target cursors in the pack's arrows, under the panels: gold over the target (dimmed on a prompt's saved
/// target), the prompt's pick blue in range, gold at its edge, red past it (retail's range tint); turned to point
/// down at the point, bobbing.
fn pointers(m: &Modern, ctx: &Context, w: &World) {
    let painter = ctx.layer_painter(LayerId::new(Order::Background, Id::unique("modern pointers")));
    let s = ctx.content_rect();
    let bob = (ctx.input(|i| i.time) as f32 * 5.0).sin() * 3.0;
    for &(fx, fy, kind, tint) in &w.modern_pointers {
        let (name, colour) =
            if kind == 1 { ("indicators/target_arrow", Color32::from_gray(170)) } else { pointer_look(m, tint) };
        let Some(sp) = m.art.sprite(name) else { continue };
        let tip = pos2(s.min.x + fx * s.width(), s.min.y + fy * s.height() + bob);
        let size = 40.0;
        let r = Rect::from_min_max(pos2(tip.x - size / 2.0, tip.y - size), pos2(tip.x + size / 2.0, tip.y));
        painter.add(paint::turned(&sp, r, 2, colour));
    }
}

/// The pack's arrow for a retail cursor tint: the plain one gold, blue (in range) the subtarget arrow, yellow (its
/// edge) gold, red (out of range) gold turned red.
fn pointer_look(m: &Modern, tint: u32) -> (&'static str, Color32) {
    match tint & 0x00ff_ffff {
        0x40_40d0 => ("indicators/subtarget", Color32::WHITE),
        0xd0_4040 => ("indicators/target_arrow", m.theme.color("pointer_far")),
        _ => ("indicators/target_arrow", Color32::WHITE),
    }
}

/// With the layer off egui is back at its size (the F12 lines).
pub fn off(ctx: &Context, m: Option<&mut Modern>) {
    let Some(m) = m else { return };
    if m.zoom != 0.0 {
        ctx.set_zoom_factor(1.0);
        m.zoom = 0.0;
    }
    if m.styled {
        let defaults = egui::Style::default();
        ctx.all_styles_mut(|s| {
            s.text_styles = defaults.text_styles.clone();
            s.spacing.scroll = defaults.spacing.scroll;
        });
        // The visuals back as the theme had them (dark or light).
        ctx.set_visuals_of(egui::Theme::Dark, egui::Visuals::dark());
        ctx.set_visuals_of(egui::Theme::Light, egui::Visuals::light());
        m.styled = false;
    }
}

/// A retail list menu as the modern pages draw it (client/partymenu.rs and the others fill it): its layout, cursor,
/// disabled rows, windowps label sprites swapped in, rows marked, values at a row's right.
pub struct MenuWin {
    pub name: &'static str,
    pub sel: u16,
    pub off: Vec<u16>,
    pub labels: Vec<(u16, usize)>,
    pub marked: Vec<u16>,
    pub values: Vec<(u16, String)>,
}

/// A panel's title row: an optional icon, the title, an optional note at the right.
struct Title<'a> {
    icon: Option<&'a str>,
    text: &'a str,
    note: Option<&'a str>,
    /// The note is a name: broken as retail's target window breaks one (`name_lines`).
    name: bool,
}

/// What drawing needs besides the panel itself: the art, egui, the game's data.
#[derive(Clone, Copy)]
struct Look<'a> {
    m: &'a Modern,
    ctx: &'a Context,
    gu: Option<&'a GameUi>,
}

/// The panels Lua mods hid; the chat window stays while typed in or needed by an event.
fn modern_hidden(w: &World) -> Vec<&'static str> {
    let mut h = w.lua.hidden_panels();
    if w.typing || super::event::active(w) || super::event::prompt(w) {
        h.retain(|p| *p != "chat");
    }
    h
}

/// The config `modern_places` key of a character's layout for one display: the window's size in pixels and the UI
/// scale (the plain name holds the character's latest layout, the template for a display not yet shown).
pub fn display_key(name: &str, window: [u32; 2], scale: u32) -> String {
    format!("{name} @{}x{} {scale}%", window[0], window[1])
}

/// Whether config `modern_places` key `key` is one of `name`'s layouts (the plain one or a display's).
pub fn layout_of(key: &str, name: &str) -> bool {
    key == name || key.strip_prefix(name).is_some_and(|rest| rest.starts_with(" @"))
}

/// What a frame's panels share.
struct Panels<'a> {
    m: &'a Modern,
    ctx: &'a Context,
    /// The game's data (status icons and texts); none in the offscreen shot.
    gu: Option<&'a GameUi>,
    layout: &'a mut Layout,
    changed: &'a mut bool,
    chat_font: &'a mut f32,
    /// The chat's All tab shows the battle lines (config modern_battle_in_all).
    battle_in_all: &'a mut bool,
    /// An action's battle lines merge (config modern_condense).
    condense: &'a mut bool,
    /// The chat tabs hidden (config modern_chat_hidden).
    chat_hidden: &'a mut Vec<String>,
    folded: &'a mut std::collections::BTreeMap<String, bool>,
    scan_kinds: &'a mut u8,
    /// The panels drawn this frame, as others dock on them (the chat window while it fades: its bottom edge).
    this: HashMap<String, Rect>,
    /// The whole room of the panels drawn folded or growing this frame (Show::full).
    rooms: HashMap<String, Rect>,
    /// Places retail works out this frame (the minimap left of the windows at the edge): the default until moved.
    retail: HashMap<String, Place>,
    /// The panel with the keys (focus_panel): drawn in the focused frame.
    focus: Option<&'static str>,
    /// The mode presets' panels' opacity this frame (modes.rs): 0 not drawn; others always drawn.
    vis: HashMap<String, f32>,
    /// Panels a Lua mod hid (ui.native.hide).
    hidden: Vec<&'static str>,
    /// Panels a Lua mod placed, scaled or faded (ui.native.place).
    placed: HashMap<String, super::lua::Placed>,
    /// Each window's opacity that is not 1 (per-window opacity: the player's, else its mod's), by panel id.
    opacity: HashMap<String, f32>,
    /// The layout editor is on (edit.rs): every panel shows and only the editor moves them.
    editing: bool,
    /// The panels drawn this frame at a fixed point (beside another, a prompt): the editor leaves them be.
    fixed: std::collections::HashSet<String>,
    /// The edge windows drawn this frame (extras.rs edge_window): the editor slides them along their edges.
    edges: std::collections::HashSet<String>,
}

/// The panel that takes the keys now, as the key dispatch (client/mod.rs) routes them: the prompt, the chat line, an
/// event's choice or input, the lists, the windows the command menu opens, the main menu, the action menu.
fn focus_panel(w: &World) -> Option<&'static str> {
    use super::{event, searchmenu, treasure};
    Some(match () {
        _ if w.confirm.is_some() => "confirm",
        _ if w.typing => "chat",
        _ if w.voice.focused() => "voice",
        _ if w.palette.0 != 0 => "macro palette",
        _ if w.ko_offer == 2 && w.dead() => "raise",
        _ if w.ko_open && w.ko_offer != 2 => "ko",
        _ if w.concierge_ui.is_some() => "window",
        _ if super::ranking::is_open(w) => "window",
        _ if w.maze.screen.is_some() => "window",
        _ if event::choice(w).is_some() => "choice",
        _ if w.gmtell.open.is_some() => "gm prompt",
        _ if event::input(w).is_some() => "event input",
        _ if event::active(w) => return None,
        _ if w.charlnk.is_some() => "charlnk",
        _ if w.polmail.line.is_some() => "msgline",
        _ if w.polmail.list.is_some() => "msglist",
        _ if w.friendui.as_ref().is_some_and(|u| u.list.is_some() && u.stat.is_none()) => "friendlist",
        _ if w.friendui.is_some() => "window",
        _ if w.settings.is_some() || w.config.is_some() || w.bluset.is_some() || w.pupset.is_some() => "window",
        _ if gmwin::shown(w) => "window",
        _ if padwin::shown(w) => "window",
        _ if modmgr::shown(w) => "window",
        _ if w.magic.is_some() || w.ability.is_some() => "list",
        _ if w.cats.is_some() => "cats",
        _ if w.inspect.up() => "check",
        _ if w.seacom_edit.is_some() => "comment",
        _ if w.chatctrl.is_some() => "chatctrl",
        _ if treasure::active(w) => "loot",
        _ if w.levelsync.is_some() => "levelsync",
        _ if w.search.is_some() && !searchmenu::refining(w) && w.arealist.is_none() => "results",
        _ if w.arealist.is_some() && w.searchmenu.is_none() => "arealist",
        _ if w.linklist.is_some() => "linklist",
        _ if w.blklist.is_some() => "blklist",
        _ if w.mogdoor.is_some() => "mogdoor",
        _ if w.menu.is_none() && super::window_over_actions(w) => "window",
        _ if w.menu.is_some() && w.cmd.sub.is_some() => "command sub",
        _ if w.menu.is_some() => "command",
        _ if w.action_menu.is_some() => "combat",
        _ => return None,
    })
}

/// VR: a popup of the chat line's (a foreground area `id`) goes with the chat window (render/vrui.rs `of`).
fn chat_popup(m: &Modern, id: egui::Id, name: &str) {
    m.vr_layers.borrow_mut().insert(egui::LayerId::new(egui::Order::Foreground, id), name.to_string());
}

/// The panel margins inside the frame; the resizable one keeps a taller strip below for its glyph.
const MARGIN: egui::Margin = egui::Margin { left: 22, right: 22, top: 16, bottom: 18 };
const ROOM_MARGIN: egui::Margin = egui::Margin { bottom: 26, ..MARGIN };

/// The panels placed by their bottom, growing upward (the chat window, the party window).
const BOTTOM: [&str; 2] = ["chat", "party"];
/// The right edge's column (the main menu, its submenu and the windows it opens): the panels placed from the right
/// keep left of it; the edge windows stay put under it.
const COLUMN: [&str; 3] = ["command", "command sub", "window"];
/// Seconds a texture of Modern::images stays undrawn before it goes.
const IMAGE_KEEP: f64 = 60.0;

/// Where a panel `size` big stands held by `a` to the rect `t`.
fn anchored(a: &Anchor, t: Rect, size: Vec2) -> Pos2 {
    t.min
        + vec2(
            a.at[0] * t.width() + a.off[0] - a.from[0] * size.x,
            a.at[1] * t.height() + a.off[1] - a.from[1] * size.y,
        )
}

/// Where each panel starts (the user's arrangement, 2026-10-26): the chat and party windows on the screen's
/// bottom, the location panel on the chat window and the combat window on it (retail's compass and action menu ride
/// the log), the target on the party window (retail's targetwi, flag 0x2000), the status icons, the command window and
/// the Timers at the left under the top bar, the main menu and the minimap at the right.
fn default_place(id: &str) -> Place {
    let at = |x, y| Place { x, y, ..Default::default() };
    let on = |to: &str| Place { anchor: Some(Anchor::on(to, 4.0, 0.0)), ..Default::default() };
    match id {
        "chat" => Place { x: 0.0121, b: 0.9998, ..Default::default() },
        "party" => Place { x: 0.8836, b: 0.9992, ..Default::default() },
        "where" => Place { anchor: Some(Anchor::on("chat", -0.5, 1.25)), ..Default::default() },
        "combat" => on("where"),
        "target" => on("party"),
        // Ours: the focus and last targets on the target panel.
        "focus" => on("target"),
        // The magic and ability windows ride on the combat window (retail's sit on the log), the list on its categories.
        "cats" => on("combat"),
        "list" => on("cats"),
        // Below zero x is from the right edge.
        "status" => at(0.0637, 0.0313),
        "command" => at(-0.0047, 0.034),
        // raid1 / raid2's places (y 48 and 150 of the 448 layout).
        "alliance1" => at(0.87, 0.107),
        "alliance2" => at(0.87, 0.335),
        // The cast bar at retail's (16, 94); the Timers on the left edge, the minimap on the right one.
        "cast" => at(0.02, 0.21),
        // The pending action's chip just over it (pending.rs).
        "pending" => at(0.02, 0.16),
        // The 0x075 countdown under it, the objective's bars under that.
        "countdown" => at(0.02, 0.28),
        "objective" => at(0.02, 0.35),
        "timers" => at(0.0, 0.2187),
        // The Timers' three windows down the same edge (the recasts where the one window was).
        "timers_recasts" => at(0.0, 0.2187),
        // The training regime lower on the same edge.
        "regime" => at(0.0, 0.6),
        // The skillchain helper on the right edge, under the minimap.
        "skillchains" => at(-0.001, 0.25),
        "minimap" => at(-0.001, 0.0353),
        // The command window: every window the command menu opens shows here. The item info rides the log as retail's
        // (mode 0, flag 0x1000).
        "window" => at(0.0047, 0.0347),
        // Ours: the Controller window over the Settings window it is opened from.
        "controller" => at(0.03, 0.06),
        "iteminfo" => on("combat"),
        // The treasure pool rides the action menu it is opened from, over the item info of its cursor's row.
        "loot" => on("iteminfo"),
        // /check beside the command window's place.
        "check" => at(0.2, 0.0347),
        // Ours: the command palette above the screen's middle.
        "palette" => at(0.38, 0.22),
        "blklist" => at(0.2, 0.0347),
        // The chat mode window rides the action menu it is opened from.
        "chatctrl" => on("combat"),
        // The comment editor sits on the log as retail's (flag 0x1000).
        "comment" => on("combat"),
        // The favourites strip over the chat window's right end.
        "favourites" => at(0.42, 0.66),
        // The top bar's help line right of the title, the network right of it (topbar.rs places the title).
        "helpwind" => Place {
            anchor: Some(Anchor { to: "titlewin".into(), from: [0.0; 2], at: [1.0, 0.0], off: [4.0, 0.0] }),
            ..Default::default()
        },
        "netstat" => Place {
            anchor: Some(Anchor { to: "helpwind".into(), from: [0.0; 2], at: [1.0, 0.0], off: [4.0, 0.0] }),
            ..Default::default()
        },
        // The map's menu at the top right, as retail's map0; Markers and Change Map's list in its place.
        "map0" | "mapv3" | "maplist" | "mapscan" => at(-0.004, 0.1),
        // Wide Scan's list at retail's (16, 48).
        "scanlist" => at(0.0083, 0.1),
        // The voice chat window (ours) near the middle, its talking list on the left edge.
        "voice" => at(0.36, 0.16),
        "voice talk" => at(0.005, 0.42),
        _ => at(0.3, 0.3),
    }
}

/// The K.O. window (retail's "menu    dead", mp_dead in Monstrosity) and the raise prompt (resynus) in the kit's
/// buttons, with retail's captions; their keys stay the client's (client/mod.rs). The K.O. window sits above the
/// screen's middle, the raise prompt on the log as comyn.
fn ko(p: &mut Panels, w: &mut World) {
    use super::{Confirm, answer_raise, mon_dead_pick, monstrosity, vana_now};
    if !w.ko_open && w.ko_offer != 2 {
        return;
    }
    let (m, Some(gu)) = (p.m, p.gu) else { return };
    let screen = p.ctx.content_rect();
    let caption = |menu: &str, k: u16, d: &str| gu.child_caption(menu, k).unwrap_or_else(|| d.to_string());
    let size = m.theme.ui;
    let font = FontId::proportional(size);
    let width = (size * 7.5).max(120.0);
    if w.ko_open {
        const W: f32 = 340.0;
        let mon = monstrosity::active(w);
        let menu = if mon { "menu    mp_dead" } else { "menu    dead" };
        let title = gu.focus_text("menu    dead", 1)[1].clone().unwrap_or_else(|| "K.O.".into());
        let focused = w.confirm.is_none() && w.ko_offer != 2;
        let s = w.ko_deadline.saturating_sub(vana_now(w));
        let left = format!("Time left  {}:{:02}", s / 60, s % 60);
        let rows: Vec<(u16, String)> = if mon {
            vec![(1, caption(menu, 1, "Retry")), (2, caption(menu, 2, "Cancel"))]
        } else {
            vec![(1, caption(menu, 1, "Back to Home Point"))]
        };
        let mut pick = None;
        let at = pos2(screen.center().x - W / 2.0, screen.min.y + screen.height() * 0.3);
        p.panel_at(
            "ko",
            Some(Title { icon: Some("icons/warning"), text: &title, note: None, name: false }),
            W,
            at,
            |ui| {
                ui.label(egui::RichText::new(&left).size(size).color(m.theme.color("text")));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for (k, label) in &rows {
                        let on = focused && (!mon || *k == w.mon_dead_sel);
                        let wide = if mon { width } else { W - 44.0 };
                        let (r, resp) = ui.allocate_exact_size(vec2(wide, size + 16.0), Sense::click());
                        let s = kit::Btn { lit: on, cursor: on, off: !focused };
                        kit::paint_button(ui.painter(), m, r, label, &font, s, resp.hovered() && focused);
                        if kit::clicked(&resp, s) {
                            pick = Some(*k);
                        }
                    }
                });
            },
        );
        match pick {
            Some(k) if mon => {
                w.mon_dead_sel = k;
                mon_dead_pick(w);
            }
            Some(_) => {
                w.confirm = Some((Confirm::HomePoint, false));
                w.sounds.push(crate::audio::Ui::Select as u32);
            }
            None => {}
        }
    }
    if w.ko_offer == 2 && w.confirm.is_none() && w.dead() {
        const W: f32 = 380.0;
        let edge = m.chat_edge.get().filter(|c| !c.1).map_or(screen.max.y, |(r, _)| r.min.y).min(screen.max.y);
        let h = m.rects.borrow().get("raise").map_or(110.0, |r| r.height());
        let at = pos2(screen.width() * 0.0121, edge - h - 6.0);
        let title = gu.focus_text("menu    resynus", 1)[1].clone().unwrap_or_else(|| "Revival".into());
        let (yes, no) = (caption("menu    resynus", 1, "Accept"), caption("menu    resynus", 2, "Decline"));
        let mut click = None;
        p.panel_at(
            "raise",
            Some(Title { icon: Some("icons/raise"), text: &title, note: None, name: false }),
            W,
            at,
            |ui| click = kit::yes_no(ui, m, "", [&yes, &no], w.raise_yes, size),
        );
        if let Some(v) = click {
            w.raise_yes = v;
            answer_raise(w, v);
            w.sounds.push(crate::audio::Ui::Select as u32);
        }
    }
}

/// The yes / no prompt (retail's comyn, stacked on the log): the kit's prompt; its keys stay retail's (Left / Right,
/// Enter, Escape is No). A click answers.
fn confirm(p: &mut Panels, w: &mut World) {
    let Some((_, yes)) = w.confirm else { return };
    let m = p.m;
    let screen = p.ctx.content_rect();
    // On the chat window, else the screen's bottom (a faded chat window folds into the screen's edge).
    let edge = m.chat_edge.get().filter(|c| !c.1).map_or(screen.max.y, |(r, _)| r.min.y).min(screen.max.y);
    let caption =
        |k: u16, d: &str| p.gu.and_then(|g| g.child_caption("menu    comyn", k)).unwrap_or_else(|| d.to_string());
    let (y_label, n_label) = (caption(1, "Yes"), caption(2, "No"));
    let text = w.confirm_text.clone();
    let h = m.rects.borrow().get("confirm").map_or(110.0, |r| r.height());
    let at = pos2(screen.width() * 0.0121, edge - h - 6.0);
    let mut click = None;
    p.panel_at("confirm", None, 380.0, at, |ui| {
        click = kit::yes_no(ui, m, &text, [&y_label, &n_label], yes, m.theme.ui)
    });
    if let Some(v) = click {
        if let Some(c) = w.confirm.as_mut() {
            c.1 = v;
        }
        w.confirm_click = Some(v);
        w.sounds.push(crate::audio::Ui::Select as u32);
    }
}

/// A list stacked on the log as comyn is (an event's choice, the Mog House door menu): the question and every row in
/// its colour (in-line colour codes as the log's), the cursor's lit and kept in view; the row clicked.
fn log_list(
    p: &mut Panels,
    id: &str,
    question: &str,
    rows: &[(String, [u8; 4])],
    cursor: usize,
    free: bool,
) -> Option<usize> {
    const W: f32 = 460.0;
    const ROW: f32 = 28.0;
    let m = p.m;
    let screen = p.ctx.content_rect();
    let edge = m.chat_edge.get().filter(|c| !c.1).map_or(screen.max.y, |(r, _)| r.min.y).min(screen.max.y);
    let h = m.rects.borrow().get(id).map_or(160.0, |r| r.height());
    let at = pos2(screen.width() * 0.0121, edge - h - 6.0);
    let mut click = None;
    p.panel_at(id, None, W, at, |ui| {
        let font = FontId::proportional(m.theme.ui);
        let job = |t: &str, base: [u8; 4], wrap: f32| chat::line_job(("", Color32::WHITE), t, base, &font, wrap);
        if !question.is_empty() {
            ui.label(job(question, [0x80; 4], W - 44.0));
            ui.add_space(6.0);
        }
        let seen = egui::Id::unique((id, "log list cursor seen"));
        let follow = ui.ctx().data(|d| d.get_temp::<usize>(seen)) != Some(cursor);
        ui.ctx().data_mut(|d| d.insert_temp(seen, cursor));
        egui::ScrollArea::vertical()
            .id_salt((id, "rows"))
            .max_height(8.0 * (ROW + 2.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (k, (text, base)) in rows.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(W - 58.0, ROW), Sense::click());
                    let face = match () {
                        _ if k == cursor => "controls/list_row_selected",
                        _ if resp.hovered() => "controls/list_row_hover",
                        _ => "controls/list_row_normal",
                    };
                    rows::face(ui.painter(), m, r, face, Color32::WHITE);
                    let clip = Rect::from_min_max(r.min, pos2(r.max.x - 8.0, r.max.y));
                    let g = ui.painter().layout_job(job(text, *base, f32::INFINITY));
                    ui.painter().with_clip_rect(clip).galley(
                        pos2(r.min.x + 24.0, r.center().y - g.size().y / 2.0),
                        g,
                        Color32::WHITE,
                    );
                    if k == cursor && follow {
                        ui.scroll_to_rect(r, None);
                    }
                    if free && resp.clicked() {
                        click = Some(k);
                    }
                    ui.add_space(2.0);
                }
            });
    });
    click
}

/// An event's choice (retail's query): its keys stay retail's (event.rs); a click picks.
fn choice(p: &mut Panels, w: &mut World) {
    let Some(c) = super::event::choice(w) else { return };
    let rows: Vec<(String, [u8; 4])> = c.options.iter().map(|o| (o.1.clone(), [0x80; 4])).collect();
    let (question, cursor) = (c.question.clone(), c.cursor);
    if let Some(k) = log_list(p, "choice", &question, &rows, cursor, w.confirm.is_none()) {
        super::event::set_choice(w, k);
        super::event::key(w, egui::Key::Enter);
    }
}

/// A GM prompt (retail's gmtell, the query's class): its keys stay gmtell.rs's; a click picks.
fn gm_prompt(p: &mut Panels, w: &mut World) {
    let Some(g) = w.gmtell.open.as_ref() else { return };
    let rows: Vec<(String, [u8; 4])> = g.options.iter().map(|o| (o.clone(), [0x80; 4])).collect();
    let (question, cursor) = (g.question.clone(), g.cursor);
    if let Some(k) = log_list(p, "gm prompt", &question, &rows, cursor, w.confirm.is_none()) {
        super::gmtell::pointer(w, k, true);
    }
}

/// An event's text input (retail's passinpu over the message line): its title (group 0xb by kind) or "Password:",
/// the text as typed with a steady caret; the keys stay event.rs's.
fn event_input(p: &mut Panels, w: &World) {
    let Some(inp) = super::event::input(w) else { return };
    let Some(gu) = p.gu else { return };
    let m = p.m;
    let title = match inp.kind {
        1..=5 => gu.group_b([0xb9, 0xbe, 0xb9, 0xc8, 0xc9][inp.kind as usize - 1]).unwrap_or_default(),
        _ => gu.child_caption("menu    passinpu", 1).unwrap_or_else(|| "Password:".into()),
    };
    let text = String::from_utf8_lossy(&inp.text).into_owned();
    let caret = inp.caret.min(text.len());
    let screen = p.ctx.content_rect();
    let edge = m.chat_edge.get().filter(|c| !c.1).map_or(screen.max.y, |(r, _)| r.min.y).min(screen.max.y);
    let h = m.rects.borrow().get("event input").map_or(80.0, |r| r.height());
    let at = pos2(screen.width() * 0.0121, edge - h - 6.0);
    let caret = text[..caret].chars().count();
    p.panel_at("event input", None, 460.0, at, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(&title).size(m.theme.ui).color(m.theme.color("gold")));
            kit::field(ui, m, &text, Some(caret), ui.available_width(), FontId::monospace(m.theme.ui), None);
        });
    });
}

/// The Mog House door menu (FUN_101d62b0): its title and rows (the exit areas while choosing one).
fn mogdoor(p: &mut Panels, w: &mut World) {
    let Some(sel) = w.mogdoor.as_ref().map(|m| m.sel) else { return };
    let (title, rows) = super::mogdoor_rows(w);
    let rows: Vec<(String, [u8; 4])> = rows.into_iter().map(|r| (r.1, r.2)).collect();
    if let Some(k) = log_list(p, "mogdoor", &title, &rows, sel, w.confirm.is_none()) {
        if let Some(m) = w.mogdoor.as_mut() {
            m.sel = k;
        }
        super::mogdoor_pick(w);
    }
}

/// How a panel shows: its title, width (and the chat window's default room), resizable, at a fixed point (beside
/// another, not moved), its frame, its exact height when known (placing it by its bottom without a frame's lag), its
/// fade, and how much of its height shows from the bottom up (the chat window folds into its bottom edge as it fades).
/// The rect returned and docked on is the part showing. `cap` is room over the frame, in the panel (the party window's
/// experience bar), counted in `height`.
struct Show<'s> {
    title: Option<Title<'s>>,
    size: Vec2,
    resizable: bool,
    at: Option<Pos2>,
    frame: &'s str,
    height: Option<f32>,
    alpha: f32,
    fold: f32,
    cap: f32,
    /// The height it grows back to, when it folds or grows (the chat window): its whole room for ui.native.rect.
    full: Option<f32>,
    /// Takes no input outside the layout editor (the top bar's boxes): clicks fall through to the world.
    inert: bool,
}

impl Default for Show<'_> {
    fn default() -> Self {
        Self {
            title: None,
            size: Vec2::ZERO,
            resizable: false,
            at: None,
            frame: "window_normal",
            height: None,
            alpha: 1.0,
            fold: 1.0,
            cap: 0.0,
            full: None,
            inert: false,
        }
    }
}

/// Where `r` stands moved onto `screen` (as egui keeps an area on screen; one larger than the screen keeps its top left).
fn on_screen(r: Rect, screen: Rect) -> Pos2 {
    pos2(
        r.min.x.min(screen.max.x - r.width()).max(screen.min.x),
        r.min.y.min(screen.max.y - r.height()).max(screen.min.y),
    )
}

/// The settings a frame's panels may change, owned, for the panels drawn outside the world's frame (the lobby, the
/// offscreen shots, tests): Panels::new borrows them.
struct PanelState {
    changed: bool,
    chat_font: f32,
    battle_in_all: bool,
    condense: bool,
    chat_hidden: Vec<String>,
    folded: std::collections::BTreeMap<String, bool>,
    scan_kinds: u8,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            changed: false,
            chat_font: 15.0,
            battle_in_all: true,
            condense: true,
            chat_hidden: Vec::new(),
            folded: Default::default(),
            scan_kinds: 7,
        }
    }
}

impl<'a> Panels<'a> {
    /// Panels over `layout` and `st`, nothing hidden, placed or faded, no focus, the editor off.
    fn new(
        m: &'a Modern,
        ctx: &'a Context,
        gu: Option<&'a GameUi>,
        layout: &'a mut Layout,
        st: &'a mut PanelState,
    ) -> Self {
        Panels {
            m,
            ctx,
            gu,
            layout,
            vis: Default::default(),
            changed: &mut st.changed,
            chat_font: &mut st.chat_font,
            battle_in_all: &mut st.battle_in_all,
            condense: &mut st.condense,
            chat_hidden: &mut st.chat_hidden,
            folded: &mut st.folded,
            scan_kinds: &mut st.scan_kinds,
            this: Default::default(),
            rooms: Default::default(),
            retail: Default::default(),
            focus: None,
            hidden: Vec::new(),
            placed: Default::default(),
            opacity: Default::default(),
            editing: false,
            fixed: Default::default(),
            edges: Default::default(),
        }
    }

    fn look(&self) -> Look<'a> {
        Look { m: self.m, ctx: self.ctx, gu: self.gu }
    }

    /// The mode's opacity for a panel (1 for every panel the modes don't list).
    fn vis(&self, id: &str) -> f32 {
        self.vis.get(id).copied().unwrap_or(1.0)
    }

    /// How far a panel has opened (0 .. 1, eased) by the theme's animation speed: one not drawn last frame opens again.
    fn opened(&self, id: &str) -> f32 {
        let anim = self.m.theme.look.anim;
        let (now, pass) = (self.m.now.get(), self.ctx.cumulative_pass_nr());
        let mut a = self.m.appear.borrow_mut();
        if !a.contains_key(id) {
            a.insert(id.to_string(), (now, pass));
        }
        let Some(e) = a.get_mut(id) else { return 1.0 };
        if e.1 + 1 < pass {
            e.0 = now;
        }
        e.1 = pass;
        if anim <= 0.0 {
            return 1.0;
        }
        let t = ((now - e.0) as f32 * anim / 0.2).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    /// A panel `width` points wide.
    fn panel(&mut self, id: &str, title: Option<Title>, width: f32, add: impl FnOnce(&mut Ui)) -> Option<Rect> {
        self.framed(id, title, width, "window_normal", add)
    }

    /// A panel in one of the pack's other frames (window_alert ...).
    fn framed(
        &mut self,
        id: &str,
        title: Option<Title>,
        width: f32,
        frame: &str,
        add: impl FnOnce(&mut Ui),
    ) -> Option<Rect> {
        self.show(id, Show { title, size: vec2(width, 0.0), frame, ..Default::default() }, |ui, _| add(ui))
    }

    /// A panel shown beside another (the command submenu): at a screen point, not moved.
    fn panel_at(
        &mut self,
        id: &str,
        title: Option<Title>,
        width: f32,
        at: Pos2,
        add: impl FnOnce(&mut Ui),
    ) -> Option<Rect> {
        self.show(id, Show { title, size: vec2(width, 0.0), at: Some(at), ..Default::default() }, |ui, _| add(ui))
    }

    /// A painter over a panel drawn this frame, for marks around its frame.
    fn over(&self, id: &str) -> egui::Painter {
        self.ctx.layer_painter(egui::LayerId::new(Order::Middle, Id::unique(("modern panel", id))))
    }

    /// A panel's place: the saved one, else its default (a bottom-placed panel saved before it had one keeps the
    /// default bottom).
    fn place(&self, id: &str) -> Place {
        // The recasts' window takes the one Timers window's saved place, the buffs' and debuffs' windows steps under it
        // (its sections' order) until they are moved.
        let below = |k: f32| {
            let r = self.place("timers_recasts");
            Place { y: r.y + 0.12 * k, anchor: None, tab: None, ..r }
        };
        let saved = self.layout.get(id).cloned().or_else(|| match id {
            "timers_recasts" => self.layout.get("timers").cloned(),
            "timers_buffs" => Some(below(1.0)),
            "timers_debuffs" => Some(below(2.0)),
            _ => None,
        });
        let mut p = saved.or_else(|| self.retail.get(id).cloned()).unwrap_or_else(|| default_place(id));
        if p.tab.as_deref().is_some_and(|h| self.gone(h)) {
            p.tab = None;
        }
        if BOTTOM.contains(&id) && p.b <= 0.0 {
            p.b = default_place(id).b;
        }
        p
    }

    /// The resizable panel's room: its saved width and height, else `size`.
    fn room(&self, id: &str, size: Vec2) -> Vec2 {
        let p = self.place(id);
        vec2(if p.w > 0.0 { p.w } else { size.x }, if p.h > 0.0 { p.h } else { size.y })
    }

    /// A panel's top left for its height `h`: held to the panel it is anchored to, else from its place.
    fn resolve(&self, id: &str, place: &Place, h: f32) -> Pos2 {
        let w = self.m.rects.borrow().get(id).map_or(0.0, |r| r.width());
        self.resolve_sized(id, place, vec2(w, h))
    }

    /// `resolve` for a panel `size` big (its width counts when held by a point right of its left, or from the right).
    fn resolve_sized(&self, id: &str, place: &Place, size: Vec2) -> Pos2 {
        let (w, h) = (size.x, size.y);
        if let Some(a) = &place.anchor
            && let Some(t) = self.target(&a.to, 0)
        {
            return anchored(a, t, size);
        }
        let s = self.ctx.content_rect();
        // A bottom-placed panel's bottom on a whole pixel (its height changing must not move it).
        let ppp = self.ctx.pixels_per_point();
        let y =
            if BOTTOM.contains(&id) { (s.height() * place.b * ppp).round() / ppp - h } else { s.height() * place.y };
        if place.x >= 0.0 {
            return pos2(s.width() * place.x, y);
        }
        // From the right edge, and left of the command column there while it is open, as retail's minimap keeps left of
        // the windows at the edge.
        let rects = self.m.rects.borrow();
        let mut right = s.width() * (1.0 + place.x);
        if !COLUMN.contains(&id) {
            for r in COLUMN.iter().filter_map(|c| self.this.get(*c).or(rects.get(*c))) {
                if r.max.x > right - w && r.min.y < y + h.max(1.0) && r.max.y > y {
                    right = right.min(r.min.x - 4.0);
                }
            }
        }
        pos2(right - w, y)
    }

    /// The rect a panel is held to: drawn this frame, else last frame, else (not shown) no size where it would stand,
    /// so what is held to it falls to what it is held to.
    fn target(&self, id: &str, depth: u8) -> Option<Rect> {
        if depth > 8 {
            return None;
        }
        // A tab group's member stands where its host does, whichever tab is shown.
        if let Some(h) = self.place(id).tab.filter(|h| h != id) {
            return self.target(&h, depth + 1);
        }
        if let Some(r) = self.this.get(id) {
            return Some(*r);
        }
        if let Some(r) = self.m.rects.borrow().get(id).copied() {
            return Some(r);
        }
        let place = self.place(id);
        let at = match &place.anchor {
            Some(a) => anchored(a, self.target(&a.to, depth + 1)?, Vec2::ZERO),
            None => self.resolve(id, &Place { anchor: None, ..place }, 0.0),
        };
        Some(Rect::from_min_size(at, Vec2::ZERO))
    }

    /// Whether `a` is held to `b`, directly or through others (a tab group's member through its host).
    fn rests_on(&self, a: &str, b: &str) -> bool {
        let mut cur = a.to_string();
        for _ in 0..8 {
            let p = self.place(&cur);
            cur = match (p.tab.filter(|h| *h != cur), p.anchor) {
                (Some(h), _) => h,
                (None, Some(x)) => x.to,
                (None, None) => return false,
            };
            if cur == b {
                return true;
            }
        }
        false
    }

    /// The panel at the root of `id`'s group: the one it is held to (or tabbed into), through others, that is held
    /// to nothing.
    fn root(&self, id: &str) -> String {
        let mut cur = id.to_string();
        for _ in 0..8 {
            let p = self.place(&cur);
            match (p.tab.filter(|h| *h != cur), p.anchor) {
                (Some(h), _) => cur = h,
                (None, Some(a)) => cur = a.to,
                (None, None) => break,
            }
        }
        cur
    }

    /// The host of the tab group `id` is in: the panel it is tabbed into, itself when others are tabbed into it.
    fn host(&self, id: &str) -> Option<String> {
        if let Some(h) = self.place(id).tab.filter(|h| h != id) {
            return Some(h);
        }
        (!self.gone(id) && self.layout.values().any(|p| p.tab.as_deref() == Some(id))).then(|| id.to_string())
    }

    /// Whether `id` is a mod's window whose mod is not running (uninstalled, turned off): its saved tabs stay, unused.
    fn gone(&self, id: &str) -> bool {
        id.starts_with("mod:") && self.m.mod_keys.borrow().as_ref().is_some_and(|k| !k.contains(id))
    }

    /// A tab group's members, its host first.
    fn members(&self, host: &str) -> Vec<String> {
        let gone = self.gone(host);
        let rest = self.layout.iter().filter(|(k, p)| !gone && p.tab.as_deref() == Some(host) && k.as_str() != host);
        std::iter::once(host.to_string()).chain(rest.map(|(k, _)| k.clone())).collect()
    }

    /// The members of `host`'s group drawn last frame or this one, in the group's order.
    fn present(&self, host: &str) -> Vec<String> {
        let (seen, now) = (self.m.tabs_seen.borrow(), self.m.tabs_now.borrow());
        let on =
            |k: &String| seen.get(host).is_some_and(|v| v.contains(k)) || now.get(host).is_some_and(|v| v.contains(k));
        self.members(host).into_iter().filter(on).collect()
    }

    /// The tabs `host`'s group shows: every member in the editor, else those drawn last frame or this one.
    fn group_tabs(&self, host: &str) -> Vec<String> {
        if self.editing { self.members(host) } else { self.present(host) }
    }

    /// Whether `id` shows as a tab: in a group with another member shown (a lone one keeps its heading).
    fn tabbed(&self, id: &str) -> bool {
        self.host(id).is_some_and(|h| self.group_tabs(&h).len() > 1)
    }

    /// Whether `id` (alone, or a tab group's host) may be held by a screen edge: it and every member on screen are edge
    /// windows.
    fn edge_capable(&self, id: &str) -> bool {
        let d = self.m.drawers.borrow();
        d.contains(id) && self.present(id).iter().all(|k| d.contains(k))
    }

    /// The member of `host`'s group shown: the one with the keys, else the tab picked, else the first open.
    fn active_tab(&self, host: &str) -> Option<String> {
        let present = self.present(host);
        if let Some(f) = self.focus.filter(|f| present.iter().any(|p| p == f)) {
            return Some(f.to_string());
        }
        let pick = self.m.tab_pick.borrow().get(host).cloned();
        pick.filter(|p| present.contains(p)).or_else(|| present.first().cloned())
    }

    /// Whether member `id`, come to draw, is the one `host`'s group shows this frame: the one active_tab names, or the
    /// first after it when that one was passed over (closed: it came before `id` last frame and has not now).
    fn draws_tab(&self, host: &str, id: &str) -> bool {
        if let Some(d) = self.m.tabs_drawn.borrow().get(host) {
            return d == id;
        }
        let Some(a) = self.active_tab(host) else { return true };
        let draws = a == id || {
            let (seen, now) = (self.m.tabs_seen.borrow(), self.m.tabs_now.borrow());
            let at = |k: &str| seen.get(host).and_then(|v| v.iter().position(|x| x == k));
            let came = now.get(host).is_some_and(|v| v.contains(&a));
            !came && matches!((at(&a), at(id)), (Some(i), Some(j)) if i < j)
        };
        if draws {
            self.m.tabs_drawn.borrow_mut().insert(host.to_string(), id.to_string());
        }
        draws
    }

    /// A panel's place moved by `d` points (kept on its side of the screen).
    fn translate(&mut self, id: &str, d: Vec2) {
        let s = self.ctx.content_rect();
        let (sw, sh) = (s.width().max(1.0), s.height().max(1.0));
        let mut p = self.place(id);
        let x = p.x + d.x / sw;
        p.x = if p.x >= 0.0 { x.clamp(0.0, 0.99) } else { x.clamp(-1.0, -0.0001) };
        if BOTTOM.contains(&id) {
            p.b = (p.b + d.y / sh).clamp(0.05, 1.0);
        } else {
            p.y = (p.y + d.y / sh).clamp(0.0, 0.99);
        }
        self.layout.insert(id.to_string(), p);
        *self.changed = true;
    }

    /// The panel itself: the pack's window frame behind its title row and contents, moved by a drag on its background
    /// unless placed beside another; a resizable one has the resize glyph in its corner. Returns its rect.
    fn show(&mut self, id: &str, o: Show, add: impl FnOnce(&mut Ui, Vec2)) -> Option<Rect> {
        // Hidden by the mode (modes.rs) or by a Lua mod (ui.native.hide): not drawn, so what docks on it falls to
        // what it sits on.
        // A mod's place (ui.native.place) fades it too, and its opacity (per-window opacity); faded out, it is
        // not drawn either.
        let placed = self.placed.get(id).copied();
        let vis = self.vis(id) * placed.map_or(1.0, |p| p.alpha) * self.opacity.get(id).copied().unwrap_or(1.0);
        // The layout editor shows every panel the modes hide or fade (but what its Show list leaves out).
        let vis = if self.editing { self.vis(id) } else { vis };
        if o.at.is_some() {
            self.fixed.insert(id.to_string());
        }
        if self.hidden.contains(&id) {
            // Where it would stand now at its last size, for a mod's replacement (ui.native.rect, HUD anchors).
            let size = self.m.sizes.borrow().get(id).copied();
            let h = o.height.or(size.map(|s| s.y)).unwrap_or(0.0);
            let at = o.at.unwrap_or_else(|| self.resolve(id, &self.place(id), h));
            self.m
                .ghosts
                .borrow_mut()
                .insert(id.to_string(), Rect::from_min_size(at, vec2(size.map_or(o.size.x, |s| s.x), h)));
            return None;
        }
        if vis <= 0.01 {
            return None;
        }
        // In a tab group: only the member shown draws, at the group's place (its host's).
        let host = if o.at.is_none() { self.host(id) } else { None };
        if let Some(hst) = &host {
            self.m.tabs_now.borrow_mut().entry(hst.clone()).or_default().push(id.to_string());
            if !self.draws_tab(hst, id) {
                return None;
            }
        }
        let key = host.clone().unwrap_or_else(|| id.to_string());
        let key = key.as_str();
        let tabs: Vec<String> = host.as_deref().map(|h| self.group_tabs(h)).unwrap_or_default();
        let opened = self.opened(id);
        let vis = vis * opened;
        let (m, ctx) = (self.m, self.ctx);
        let screen = ctx.content_rect();
        let mut place = self.place(key);
        let room = if o.resizable { self.room(key, o.size) } else { o.size };
        let h = o.height.or_else(|| m.rects.borrow().get(key).map(|r| r.height())).unwrap_or(0.0);
        // A mod's top left (window pixels, negative from the right or bottom edge) makes it a panel at a fixed point:
        // the player's drag no longer moves it, and its place stays saved.
        let ppp = ctx.pixels_per_point();
        let at = o.at.or_else(|| {
            let p = placed.filter(|p| p.x.is_some() || p.y.is_some())?;
            let own = self.resolve(key, &place, h);
            let side =
                |v: Option<f32>, edge: f32, own: f32| v.map_or(own, |v| if v < 0.0 { edge + v / ppp } else { v / ppp });
            Some(pos2(side(p.x, screen.max.x, own.x), side(p.y, screen.max.y, own.y)))
        });
        let mut pos = at.unwrap_or_else(|| self.resolve(key, &place, h));
        // A tab group of edge windows held by a screen edge stands on it as one of them.
        let held = (host.is_some() && at.is_none() && !place.float && place.anchor.is_none() && self.edge_capable(key))
            .then(|| {
                let size = vec2(m.rects.borrow().get(key).map_or(room.x, |r| r.width()), h);
                let (side, at) = extras::held_at(m, &place, screen, size);
                pos = at;
                self.edges.insert(key.to_string());
                (side, size)
            });
        // The command window steps right of a retail window it would hide (they draw under every panel): the item
        // pickers a page opens at the top left (Set Bazaar's prices, the hand-over).
        if id == "window" && at.is_none() {
            let size = vec2(o.size.x.max(1.0), h.max(1.0));
            for _ in 0..4 {
                let r = Rect::from_min_size(pos, size).shrink(2.0);
                let Some(right) =
                    m.retail.borrow().iter().filter(|f| f.intersects(r)).map(|f| f.max.x).reduce(f32::max)
                else {
                    break;
                };
                pos.x = right + 8.0;
            }
        }
        // A panel running past the screen's bottom rises until it fits (its place stays): rows under the edge could be
        // walked to but not seen.
        if at.is_none() && o.height.is_none() && !BOTTOM.contains(&key) && h > 0.0 {
            pos.y = pos.y.min(screen.max.y - h).max(screen.min.y);
        }
        // A panel placed by its exact height is kept on screen here, by that height: egui keeps an area on screen by its
        // size last frame, and shrinking against the screen's bottom (the chat window at its default place) that
        // lifted it by the height just lost, a pixel or a few more or less every frame, so its bottom edge shook.
        let exact = at.is_none() && o.height.is_some();
        if exact {
            let w = if o.resizable { room.x } else { m.rects.borrow().get(id).map_or(o.size.x, |r| r.width()) };
            pos = on_screen(Rect::from_min_size(pos, vec2(w, h)), screen);
        }
        let margin = match held {
            // Room under the contents for the size grip.
            Some((side, _)) if o.resizable => {
                egui::Margin { top: ROOM_MARGIN.top, bottom: ROOM_MARGIN.bottom, ..extras::held_margin(side) }
            }
            Some((side, _)) => extras::held_margin(side),
            None if o.resizable => ROOM_MARGIN,
            None => MARGIN,
        };
        let mut held_drag = None;
        // The most its contents may take: on screen about the point it is held by (another panel's bottom keeps its
        // bottom, so it grows up), else below its top.
        let most = {
            let fy = match &place.anchor {
                _ if at.is_some() || held.is_some() => 0.0,
                Some(a) if self.target(&a.to, 0).is_some() => a.from[1].clamp(0.0, 1.0),
                _ if BOTTOM.contains(&key) => 1.0,
                _ => 0.0,
            };
            let y = pos.y + fy * h;
            let up = if fy > 0.0 { (y - screen.min.y) / fy } else { f32::INFINITY };
            let down = if fy < 1.0 { (screen.max.y - y) / (1.0 - fy) } else { f32::INFINITY };
            up.min(down)
        };
        let (title, frame, alpha, fold) = (o.title, o.frame, o.alpha, o.fold.clamp(0.0, 1.0));
        // The panel with the keys in the focused frame.
        let frame = if frame == "window_normal" && self.focus == Some(id) { "window_focused" } else { frame };
        // A panel at a fixed point may stand partly off screen (the Timers slid in).
        let shown = egui::Area::new(Id::unique(("modern panel", id)))
            .order(if id == edit::EDITOR { Order::Foreground } else { Order::Middle })
            .current_pos(pos)
            // The editor's window moves under the editor too (where it is kept: edit.rs toolbar).
            .movable((at.is_none() && !self.editing && held.is_none()) || id == edit::EDITOR)
            .interactable(!o.inert || self.editing)
            .constrain(at.is_none() && !exact && held.is_none())
            .show(ctx, |ui| {
                ui.multiply_opacity(vis);
                // An area offers its contents only last frame's size: all the room it has, or a page grown taller (a
                // scroll area in it) stays clipped at its first height. Measured from its top, one held by its bottom
                // and folded had only the gap under that to grow by each frame.
                // Not for the panels placed by their exact height (the chat window folding, the party window).
                if o.height.is_none() && !o.resizable {
                    ui.set_max_height(most.max(ui.min_rect().height()));
                }
                if fold < 1.0 {
                    let top = pos.y + h * (1.0 - fold);
                    ui.set_clip_rect(ui.clip_rect().intersect(Rect::from_min_max(
                        pos2(f32::NEG_INFINITY, top),
                        pos2(f32::INFINITY, f32::INFINITY),
                    )));
                }
                // Held by an edge: its border on the held side runs past the screen, clipped there (and under the top bar).
                let back = match held {
                    Some(_) => ui.painter().with_clip_rect(Rect::from_min_max(pos2(screen.min.x, pos.y), screen.max)),
                    None => ui.painter().clone(),
                };
                let bg = back.add(Shape::Noop);
                // Held, the background moves it along its edge or off it (sensed under the contents, last frame's size).
                if let Some((_, size)) = held {
                    let d =
                        ui.interact(Rect::from_min_size(pos, size), Id::unique(("modern held", key)), Sense::drag());
                    held_drag = extras::EdgeDrag::of(&d);
                    if d.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    } else if d.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                    }
                }
                if o.cap > 0.0 {
                    let keep = ui.spacing().item_spacing.y;
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.allocate_exact_size(vec2(room.x, o.cap), Sense::hover());
                    ui.spacing_mut().item_spacing.y = keep;
                }
                let inner = egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                    ui.set_width(room.x - margin.sum().x);
                    ui.visuals_mut().override_text_color = Some(m.theme.color("text"));
                    if tabs.len() > 1 {
                        let titles = m.titles.borrow();
                        let labels: Vec<String> =
                            tabs.iter().map(|t| titles.get(t).cloned().unwrap_or_else(|| edit::name(t))).collect();
                        drop(titles);
                        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                        let open = tabs.iter().position(|t| t == id);
                        let hst = host.clone().unwrap_or_default();
                        for (k, resp) in
                            tabs::strip(ui, m, &format!("tabs {hst}"), &refs, open, None).iter().enumerate()
                        {
                            m.tab_rects.borrow_mut().push((hst.clone(), tabs[k].clone(), resp.rect));
                            if resp.clicked() {
                                m.tab_pick.borrow_mut().insert(hst.clone(), tabs[k].clone());
                            }
                        }
                        ui.add_space(6.0);
                    }
                    if let Some(t) = &title {
                        title_row(ui, m, t);
                        ui.add_space(6.0);
                    }
                    add(ui, room);
                });
                let r = inner.response.rect;
                let showing = Rect::from_min_max(pos2(r.min.x, r.max.y - r.height() * fold), r.max);
                let shape = match held {
                    Some((side, _)) => extras::edge_frame_shape(showing, side, true, m, true, 16),
                    None => borders::window(m, frame, showing),
                };
                back.set(bg, paint::faded(shape, alpha));
                if !o.resizable {
                    return None;
                }
                // The glyph sits left of the frame's corner ornament; the whole corner takes the drag.
                let g = ui.interact(
                    Rect::from_min_max(r.max - vec2(44.0, 28.0), r.max),
                    Id::unique(("modern grip", id)),
                    Sense::drag(),
                );
                let lit = g.hovered() || g.dragged();
                if let Some(s) = m.art.sprite("controls/resize") {
                    let c = if lit { Color32::WHITE } else { Color32::from_gray(170) };
                    ui.painter().add(paint::image(&s, r.max - vec2(40.0, 24.0), 16.0, c.gamma_multiply(alpha)));
                }
                if lit {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                }
                g.dragged().then(|| g.drag_delta())
            });
        m.vr_layers.borrow_mut().insert(shown.response.layer_id, id.to_string());
        // Opening: rising into place as it fades in.
        if opened < 1.0 {
            ctx.transform_layer_shapes(
                shown.response.layer_id,
                egui::emath::TSTransform::from_translation(vec2(0.0, (1.0 - opened) * 10.0)),
            );
        }
        // The menu's windows draw over the edge windows (they stay where they were put).
        if COLUMN.contains(&id) {
            ctx.move_to_top(shown.response.layer_id);
        }
        // A mod's scale, about the corner it names (the top left by default); the pointer is transformed with it.
        let scale = placed.map_or(1.0, |p| p.scale);
        let (fx, fy) = placed.map_or((0.0, 0.0), |p| p.origin);
        let area = shown.response.rect;
        let pivot = area.min + vec2(area.width() * fx, area.height() * fy);
        let zoom = egui::emath::TSTransform::new(pivot.to_vec2() * (1.0 - scale), scale);
        m.sizes.borrow_mut().insert(id.to_string(), area.size());
        if (scale - 1.0).abs() > 0.001 {
            ctx.set_transform_layer(shown.response.layer_id, zoom);
            m.scaled.borrow_mut().insert(id.to_string());
        } else if m.scaled.borrow_mut().remove(id) {
            ctx.set_transform_layer(shown.response.layer_id, egui::emath::TSTransform::IDENTITY);
        }
        let mut r = shown.response.rect;
        if exact {
            // Dragged past the screen's edge, it is saved where it will show.
            r = Rect::from_min_size(on_screen(Rect::from_min_size(r.min, vec2(r.width(), h)), screen), r.size());
        }
        // A panel placed by its bottom or its right (on another, on the screen's bottom or right, or risen to fit) is
        // placed by last frame's size, so the frame it grows or shrinks (the item info moving to a longer item, a tab of
        // another width) it stood off by that much, then jumped. It moves now by the size it was drawn at.
        let last_w = m.rects.borrow().get(key).map_or(0.0, |r| r.width());
        if at.is_none()
            && !exact
            && held.is_none()
            && m.dragging.borrow().as_deref() != Some(id)
            && ((r.height() - h).abs() > 0.5 || (r.width() - last_w).abs() > 0.5)
        {
            let corner = |size: Vec2| {
                let p = self.resolve_sized(key, &place, size);
                if o.height.is_none() && !BOTTOM.contains(&key) && size.y > 0.0 {
                    pos2(p.x, p.y.min(screen.max.y - size.y).max(screen.min.y))
                } else {
                    p
                }
            };
            let d = corner(r.size()) - corner(vec2(last_w, h));
            if d.length() > 0.01 {
                ctx.transform_layer_shapes(shown.response.layer_id, egui::emath::TSTransform::from_translation(d));
                r = r.translate(d);
            }
        }
        let showing = zoom * Rect::from_min_max(pos2(r.min.x, r.max.y - r.height() * fold), r.max);
        // Placement trace (debug), only when a panel moves.
        thread_local!(static SEEN: std::cell::RefCell<HashMap<String, Pos2>> = Default::default());
        if log::log_enabled!(log::Level::Debug)
            && SEEN.with(|s| s.borrow_mut().insert(id.to_string(), pos).is_none_or(|p| (p - pos).length() > 0.5))
        {
            log::debug!("panel {id}: pos {pos:?} h {h} rect {r:?} showing {showing:?} anchor {:?}", place.anchor);
        }
        self.this.insert(id.to_string(), showing);
        if key != id {
            self.this.insert(key.to_string(), showing);
        }
        if let Some(fh) = o.full {
            self.rooms.insert(id.to_string(), zoom * Rect::from_min_max(pos2(r.min.x, r.max.y - fh), r.max));
        }
        if id == edit::EDITOR && shown.response.dragged() {
            m.edit.borrow_mut().at = Some(shown.response.rect.min);
        }
        if at.is_some() {
            return Some(showing);
        }
        if let Some(d) = held_drag
            && !self.editing
        {
            extras::edge_drag(self, key, showing, 16, d);
            place = self.place(key);
        }
        let mut changed = false;
        let bottom = BOTTOM.contains(&key);
        let (sw, sh) = (screen.width().max(1.0), screen.height().max(1.0));
        // egui drags a movable window from the press: a click that never moves it leaves its place (and dock) alone.
        let moved = shown.response.total_drag_delta().is_some_and(|d| d.length() > 2.0);
        let root = self.root(key);
        if shown.response.dragged() && (moved || m.dragging.borrow().as_deref() == Some(id)) && root != id {
            // Held to another: the whole group moves, by how far this one was dragged.
            *m.dragging.borrow_mut() = Some(id.to_string());
            m.arranging.set(true);
            let d = r.min - pos;
            if d.length() > 0.0 {
                self.translate(&root, d);
            }
        } else if shown.response.dragged() && (moved || m.dragging.borrow().as_deref() == Some(id)) {
            *m.dragging.borrow_mut() = Some(id.to_string());
            m.arranging.set(true);
            place.x = r.min.x / sw;
            if bottom {
                // From its top and the height it is placed by: a drawn rect a pixel taller crept it down every frame.
                place.b = (r.min.y + if h > 0.0 { h } else { r.height() }) / sh;
            } else {
                place.y = r.min.y / sh;
            }
            changed = true;
        }
        if shown.response.drag_stopped() && m.dragging.borrow().as_deref() == Some(id) {
            *m.dragging.borrow_mut() = None;
            // A window that may be held by a screen edge (a tab group of them too), let go by one, is held there.
            if root == key
                && self.edge_capable(key)
                && let Some(pl) = extras::edge_hold(m, &place, r, screen)
            {
                place = pl;
                changed = true;
            }
        }
        // A resize moves the bottom with the pointer: a bottom-placed panel keeps its top.
        if let Some(g) = shown.inner {
            let tall = if room.y > 0.0 { room.y } else { r.height() };
            (place.w, place.h) = ((room.x + g.x).max(240.0), (tall + g.y).max(60.0));
            if bottom && place.anchor.is_none() {
                place.b = (r.min.y + if h > 0.0 { h } else { r.height() } + g.y) / sh;
            }
            m.arranging.set(true);
            changed = true;
        }
        if changed {
            self.layout.insert(key.to_string(), place);
            *self.changed = true;
        }
        Some(showing)
    }
}

impl Modern {
    /// Whether keyboard list `key`'s cursor moved to `at` since last frame: the row then scrolls into view (only then,
    /// so the wheel stays free).
    pub(super) fn moved(&self, key: &'static str, at: usize) -> bool {
        self.cursors.borrow_mut().insert(key, at) != Some(at)
    }

    /// A tooltip (ours) while the pointer rests on `r` and `ui`'s layer is the one under it: `title` in gold over `body`
    /// in the pack's tooltip frame.
    pub fn tip(&self, ui: &Ui, r: Rect, title: &str, body: &str) {
        self.tip_with(ui, r, || (title.to_string(), body.to_string()));
    }

    /// `tip` with its text made only while the pointer is on `r`.
    pub fn tip_with(&self, ui: &Ui, r: Rect, text: impl FnOnce() -> (String, String)) {
        let ctx = ui.ctx();
        let Some(at) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        if r.contains(at) && ctx.layer_id_at(at) == Some(ui.layer_id()) {
            let (title, body) = text();
            self.tip_at(ctx, at, &title, &body);
        }
    }

    /// The tooltip by the pointer at `at`, once it has rested a moment (none while dragging).
    pub fn tip_at(&self, ctx: &Context, at: Pos2, title: &str, body: &str) {
        if title.is_empty() && body.is_empty() {
            return;
        }
        self.tip_framed(ctx, at, "window_tooltip", 300.0, |ui| {
            if !title.is_empty() {
                ui.label(
                    egui::RichText::new(title)
                        .size(self.theme.ui)
                        .family(FontFamily::Name(STRONG.into()))
                        .color(self.theme.color("gold")),
                );
            }
            if !body.is_empty() {
                gametext::label(ui, self, body, self.theme.small, self.theme.color("text"));
            }
        });
    }

    /// A tooltip in the pack's `frame`, at most `width` wide, by the pointer at `at` once it has rested a moment (none
    /// while dragging).
    pub fn tip_framed(&self, ctx: &Context, at: Pos2, frame: &str, width: f32, add: impl FnOnce(&mut Ui)) {
        const REST: f32 = 0.35;
        if ctx.dragged_id().is_some() {
            return;
        }
        let still = ctx.input(|i| i.pointer.time_since_last_movement());
        if still < REST {
            ctx.request_repaint_after(std::time::Duration::from_secs_f32(REST - still));
            return;
        }
        egui::Area::new(Id::unique("modern tip"))
            .order(Order::Tooltip)
            .fixed_pos(at + vec2(16.0, 20.0))
            .constrain(true)
            .interactable(false)
            .show(ctx, |ui| {
                let bg = ui.painter().add(Shape::Noop);
                // Clear room inside the frame's border art all the way round.
                let inset = self.art.frame(frame).map_or(6.0, |f| f.inset);
                let margin = egui::Margin::symmetric((inset + 12.0).round() as i8, (inset + 10.0).round() as i8);
                let inner = egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                    ui.set_max_width(width);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    add(ui);
                });
                ui.painter().set(bg, borders::window(self, frame, inner.response.rect));
            });
    }

    fn grid(&self, w: &World, gu: &GameUi) -> String {
        let mut g = self.grid.borrow_mut();
        if g.0.is_none_or(|t| t.elapsed().as_secs_f32() >= 0.5) {
            *g = (Some(std::time::Instant::now()), super::map::grid_text(w, gu.map_regions()));
        }
        g.1.clone()
    }

    /// `key`'s texture, made from `make`'s image the first time (None: there is none, remembered too); kept while it
    /// is drawn. The id is for this frame only: one not drawn for IMAGE_KEEP is freed, so ask again each frame rather
    /// than keep it.
    fn texture(
        &self,
        ctx: &Context,
        key: &str,
        make: impl FnOnce() -> Option<egui::ColorImage>,
    ) -> Option<egui::TextureId> {
        let now = ctx.input(|i| i.time);
        let mut images = self.images.borrow_mut();
        if let Some(e) = images.get_mut(key) {
            e.1 = now;
            return e.0.as_ref().map(|t| t.id());
        }
        let t = make().map(|img| ctx.load_texture(key, img, egui::TextureOptions::LINEAR));
        let id = t.as_ref().map(|t| t.id());
        images.insert(key.to_string(), (t, now));
        id
    }

    /// Textures not drawn for IMAGE_KEEP seconds go (every zone's map, every name and every version of a mod's
    /// image stayed for the session); made again if drawn again.
    fn prune_images(&self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if now - self.images_pruned.get() < 5.0 {
            return;
        }
        self.images_pruned.set(now);
        self.images.borrow_mut().retain(|_, e| now - e.1 <= IMAGE_KEEP);
    }

    /// A menu sprite from the game's files (a list's spell or ability icon) as an egui texture.
    fn sprite_icon(&self, ctx: &Context, gu: &GameUi, lib: &str, index: usize) -> Option<egui::TextureId> {
        self.texture(ctx, &format!("sprite {lib}:{index}"), || {
            let (w, h, rgba) = gu.sprite_rgba(lib, index)?;
            Some(egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
        })
    }

    /// A mod's chat icon (chaticons.rs) as an egui texture.
    pub fn chat_icon(&self, ctx: &Context, k: usize) -> Option<egui::TextureId> {
        self.texture(ctx, &super::chaticons::texture(k), || {
            let (w, h, rgba) = super::chaticons::get(k)?;
            Some(egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
        })
    }

    /// A name sprite's caption as text, read once.
    fn caption(&self, gu: &GameUi, lib: &str, index: usize) -> Option<String> {
        self.captions
            .borrow_mut()
            .entry((lib.to_string(), index))
            .or_insert_with(|| gu.sprite_caption(lib, index))
            .clone()
    }

    /// An item's icon from the game's files (32 x 32) as an egui texture.
    fn item_icon(&self, ctx: &Context, info: &super::items::ItemCache, id: u16) -> Option<egui::TextureId> {
        use crate::inventory::ItemInfo;
        self.texture(ctx, &format!("item {id}"), || {
            Some(egui::ColorImage::from_rgba_unmultiplied([32, 32], &info.icon(id)?))
        })
    }

    /// Ours: no line of the macro that names a spell or ability (/ma, /ja, /pet, /ws) can be used now; one with none
    /// never greys.
    fn macro_off(&self, w: &World, m: &super::macros::Macro) -> bool {
        let mut any = false;
        let mut acts = self.macro_acts.borrow_mut();
        for k in 0..6 {
            let line = crate::dat::font::decode_sjis(m.line(k));
            if line.is_empty() {
                continue;
            }
            let act = match acts.get(&line) {
                Some(a) => *a,
                // Not kept before the name tables load: every line would read as no action.
                None if w.names.is_none() || w.actions.is_none() => continue,
                None => *acts.entry(line.clone()).or_insert_with(|| super::textcmd::line_action(w, &line)),
            };
            let Some((kind, id)) = act else { continue };
            any = true;
            if super::magic::action_ready(w, kind, id) {
                return false;
            }
        }
        any
    }

    /// A status icon and its uv: the pack's (status_map.tsv, ours), else the game's (config 0x99 bit 2: the small set),
    /// made once.
    fn status_icon(&self, ctx: &Context, gu: &GameUi, small: bool, id: u16) -> Option<(egui::TextureId, Rect)> {
        if let Some(s) = status_art().get(&id).and_then(|name| self.art.sprite(&format!("status/{name}"))) {
            return Some((s.tex, s.uv));
        }
        let t = self.texture(ctx, &format!("status {}:{id}", small as u8), || {
            let (w, h, rgba) = gu.status_rgba(small, id)?;
            Some(egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
        });
        t.map(|t| (t, FULL_UV))
    }

    /// A spell's or ability's list icon and its uv: ours for its picture (magic::picture), else the game's sprite.
    fn list_icon(
        &self,
        ctx: &Context,
        gu: &GameUi,
        lib: &str,
        index: usize,
        picture: Option<u16>,
    ) -> Option<(egui::TextureId, Rect)> {
        if let Some(s) = picture.and_then(action_art).and_then(|id| self.art.sprite(id)) {
            return Some((s.tex, s.uv));
        }
        self.sprite_icon(ctx, gu, lib, index).map(|t| (t, FULL_UV))
    }

    /// A magic or ability list row's icon (ours for spells and abilities, the game's for mounts and emotes).
    fn row_icon(
        &self,
        ctx: &Context,
        gu: &GameUi,
        w: &World,
        kind: super::magic::Kind,
        id: u16,
    ) -> Option<(egui::TextureId, Rect)> {
        let (lib, k) = super::magic::row_icon(w, kind, id)?;
        self.list_icon(ctx, gu, lib, k, super::magic::picture(w, kind, id))
    }
}

/// A whole texture's uv.
const FULL_UV: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

/// Our art for a spell's or ability's list picture (magic::picture; assets/modern/action_map.tsv, alike pictures
/// sharing one), as a manifest id.
pub fn action_art(picture: u16) -> Option<&'static str> {
    static MAP: std::sync::OnceLock<HashMap<u16, String>> = std::sync::OnceLock::new();
    let map = MAP.get_or_init(|| {
        include_str!("../../../assets/modern/action_map.tsv")
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .filter_map(|(k, n)| Some((k.parse().ok()?, format!("actions/{n}"))))
            .collect()
    });
    map.get(&picture).map(String::as_str)
}

/// A numbered effect's count (Copy Image, Finishing Move, Aftermath, the Dazes), drawn as text over our art, which
/// leaves it out; none for a retail icon (its count is in the image).
fn status_count(id: u16) -> Option<&'static str> {
    if !status_art().contains_key(&id) {
        return None;
    }
    Some(match id {
        66 | 270 | 381 => "1",
        271 | 382 | 387 | 392 | 397 | 444 => "2",
        272 | 383 | 388 | 393 | 398 | 445 => "3",
        384 | 389 | 394 | 399 => "4",
        385 | 390 | 395 | 400 => "5",
        588 => "6",
        446 => "4+",
        _ => return None,
    })
}

/// Draws effect `id`'s count, if it has one, on the icon at `r`'s lower right corner: about half the icon's height,
/// at least 9 points.
fn draw_status_count(painter: &egui::Painter, r: Rect, id: u16) {
    if let Some(n) = status_count(id) {
        corner_number(painter, r, n, Color32::WHITE);
    }
}

/// A number on an icon's lower right corner (Utsusemi's shadows, a party member's level).
fn corner_number(painter: &egui::Painter, r: Rect, n: &str, colour: Color32) {
    let font = FontId::new((r.height() * 0.54).clamp(9.0, 16.0), FontFamily::Name(STRONG.into()));
    paint::outlined(painter, pos2(r.max.x + 1.0, r.max.y + 2.0), egui::Align2::RIGHT_BOTTOM, n, font, colour);
}

/// Our status icons by status id (assets/modern/status_map.tsv: ids sharing a retail image share ours).
fn status_art() -> &'static HashMap<u16, &'static str> {
    static MAP: std::sync::OnceLock<HashMap<u16, &'static str>> = std::sync::OnceLock::new();
    MAP.get_or_init(|| {
        include_str!("../../../assets/modern/status_map.tsv")
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .filter_map(|(id, n)| Some((id.parse().ok()?, n)))
            .collect()
    })
}

fn title_row(ui: &mut Ui, m: &Modern, t: &Title) {
    title_row_in(ui, m, t, m.theme.color("gold"));
}

/// A title row in another colour (the target's name in its retail name colour).
///
/// Ours: the note keeps to the room the title leaves (a long target name over "Commands" ran under the title). A name
/// note breaks in two as retail's target window breaks a name (FUN_101c9fa0, see `name_lines`), and the row grows to
/// hold both lines; another note is cut. A title too long for the row leaves the note at least 40% of it.
fn title_row_in(ui: &mut Ui, m: &Modern, t: &Title, colour: egui::Color32) {
    const GAP: f32 = 12.0;
    let width = ui.available_width();
    let icon = t.icon.and_then(|i| m.art.sprite(i));
    let lead = if icon.is_some() { 34.0 } else { 0.0 };
    let font = FontId::new(m.theme.title, FontFamily::Name(STRONG.into()));
    let small = FontId::proportional(m.theme.small);
    let muted = m.theme.color("muted");
    let painter = ui.painter().clone();
    let measure = |s: &str| painter.layout_no_wrap(s.to_string(), small.clone(), muted).size().x;
    let full = painter.layout_no_wrap(t.text.to_string(), font.clone(), colour).size().x;
    let note_w = t.note.map(measure).unwrap_or(0.0);
    let title_room =
        (if t.note.is_some() { width - lead - GAP - note_w.min(0.4 * width) } else { width - lead }).max(0.0);
    let title = one_line(&painter, t.text, font, colour, title_room);
    let room = (width - lead - full.min(title_room) - GAP).max(0.0);
    let lines = match t.note {
        Some(n) if t.name => {
            let mut cache = m.name_split.borrow_mut();
            match &*cache {
                Some((s, r, l)) if s == n && *r == room.to_bits() => l.clone(),
                _ => {
                    let l = name_lines(n, room, &measure);
                    *cache = Some((n.to_string(), room.to_bits(), l.clone()));
                    l
                }
            }
        }
        Some(n) => vec![n.to_string()],
        None => Vec::new(),
    };
    let line_h = painter.layout_no_wrap("Ag".into(), small.clone(), muted).size().y;
    let h = 28.0f32.max(lines.len() as f32 * line_h + 2.0);
    let (r, _) = ui.allocate_exact_size(vec2(width, h), egui::Sense::hover());
    if m.theme.look.frame == borders::Style::Neon {
        neon::title_rule(&painter, m, r);
    }
    if let Some(s) = icon {
        painter.add(paint::image(&s, pos2(r.min.x, r.center().y - 13.0), 26.0, egui::Color32::WHITE));
    }
    painter.galley(pos2(r.min.x + lead, r.center().y - title.size().y / 2.0), title, colour);
    let top = r.center().y - lines.len() as f32 * line_h / 2.0;
    for (k, l) in lines.iter().enumerate() {
        let g = one_line(&painter, l, small.clone(), muted, room);
        painter.galley(pos2(r.max.x - g.size().x, top + k as f32 * line_h), g, muted);
    }
}

/// A name in at most two lines of `room`, as retail's target window breaks one (FUN_101c9fa0): one line when it fits
/// and has no ':'; else broken after the first ':' before the fit, else after the last ' ', '-', '@', ''' or ':' from
/// the fit down to a quarter of it, else at the fit; when what is left still does not fit, cut at the fit, and the
/// rest ends in an ellipsis (`one_line` when drawn). Ours: measured in chars by `measure`, not fontshp bytes, and the
/// search starts at the fit, not retail's fit + 1 (which can leave the first line one char over).
fn name_lines(s: &str, room: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let text = |a: usize, b: usize| c[a..b].iter().collect::<String>();
    let fit = (0..=c.len()).take_while(|&n| measure(&text(0, n)) <= room).last().unwrap_or(0);
    let colon = c.iter().position(|&ch| ch == ':');
    if fit >= c.len() && colon.is_none() {
        return vec![s.to_string()];
    }
    let brk = |ch: char| matches!(ch, ' ' | '-' | '@' | '\'' | ':');
    let cut = match colon {
        Some(i) if i < fit && i + 1 != fit => i + 1,
        _ => (fit / 4..=fit.min(c.len().saturating_sub(1))).rev().find(|&i| brk(c[i])).map_or(fit, |i| i + 1),
    };
    let cut = cut.clamp(1, c.len().max(1));
    let cut = if measure(text(cut, c.len()).trim_start()) <= room { cut } else { fit.max(1).min(c.len()) };
    let first = text(0, cut).trim_end().to_string();
    let rest = text(cut, c.len()).trim_start().to_string();
    if rest.is_empty() { vec![first] } else { vec![first, rest] }
}

/// `text` on one line of at most `width`, cut with an ellipsis.
pub(super) fn one_line(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    colour: egui::Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, colour);
    job.wrap = egui::text::TextWrapping {
        max_width: width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    painter.layout_job(job)
}

#[cfg(test)]
mod layout_tests {
    use super::{display_key, layout_of, name_lines};

    #[test]
    fn long_names_break_like_the_target_window() {
        // 10 px a char.
        let w = |s: &str| 10.0 * s.chars().count() as f32;
        assert_eq!(name_lines("Goblin", 100.0, &w), vec!["Goblin"]);
        assert_eq!(name_lines("Ophiotaurus of the Western", 120.0, &w), vec!["Ophiotaurus", "of the Western"]);
        assert_eq!(name_lines("Qu'Bia: Arena", 200.0, &w), vec!["Qu'Bia:", "Arena"]);
        assert_eq!(name_lines("Abcdefghijklmnopqrstuvwxyz", 100.0, &w), vec!["Abcdefghij", "klmnopqrstuvwxyz"]);
    }

    #[test]
    fn display_layouts_belong_to_their_character() {
        let k = display_key("Naji", [2560, 1440], 60);
        assert_eq!(k, "Naji @2560x1440 60%");
        assert!(layout_of(&k, "Naji") && layout_of("Naji", "Naji"));
        assert!(!layout_of(&k, "Naj") && !layout_of("Najim @1920x1080 60%", "Naji"));
    }

    /// Every icon the picture map names is in an atlas, its SVG in the pack.
    #[test]
    fn action_art_is_packed() {
        let svg = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/modern/svg");
        for l in include_str!("../../../assets/modern/action_map.tsv").lines() {
            let (k, _) = l.split_once('\t').unwrap();
            let id = super::action_art(k.parse().unwrap()).unwrap();
            assert!(super::sprite_pixels(id).is_some_and(|(w, h, _)| (w, h) == (128, 128)), "{id}");
            assert!(svg.join(format!("{id}.svg")).exists(), "{id}");
        }
    }
}

#[cfg(test)]
mod panel_tests {
    use super::*;
    use crate::client::egui_pass;

    /// A group whose shown tab closes is drawn that frame: by the next member to come, or (one that came before it)
    /// in egui's second pass.
    #[test]
    fn a_closed_tab_hands_the_group_on_at_once() {
        // The members drawn each frame ("m" shown until it closes in the last), and the one each frame shows.
        let cases: [(&[&str], &[&str], [&str; 4]); 2] =
            [(&["a", "m", "b"], &["a", "b"], ["a", "m", "m", "b"]), (&["a", "m"], &["a"], ["a", "m", "m", "a"])];
        for (open, after, want) in cases {
            let ctx = egui::Context::default();
            egui_pass(&ctx, egui::RawInput::default(), |_| {});
            let m = Modern::new(&ctx);
            let mut layout = Layout::new();
            layout.insert("a".into(), Place { x: 0.3, y: 0.3, ..Default::default() });
            for k in &open[1..] {
                layout.insert(k.to_string(), Place { tab: Some("a".into()), ..Default::default() });
            }
            m.tab_pick.borrow_mut().insert("a".into(), "m".into());
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
            for (f, want) in want.iter().enumerate() {
                let raw =
                    egui::RawInput { screen_rect: Some(screen), time: Some(f as f64 * 0.5), ..Default::default() };
                // The last pass's: a pass egui runs again shows nothing.
                let drawn = std::cell::RefCell::new(Vec::new());
                egui_pass(&ctx, raw, |ui| {
                    m.new_frame();
                    let mut ps = PanelState::default();
                    let mut p = Panels::new(&m, ui.ctx(), None, &mut layout, &mut ps);
                    let ids = if f < 3 { open } else { after };
                    *drawn.borrow_mut() = ids
                        .iter()
                        .filter(|id| {
                            p.panel(id, None, 200.0, |ui| {
                                ui.label("x");
                            })
                            .is_some()
                        })
                        .copied()
                        .collect();
                    m.hold_blank_groups(ui.ctx(), &mut p.this);
                    *m.rects.borrow_mut() = std::mem::take(&mut p.this);
                });
                assert_eq!(drawn.into_inner(), [*want], "{open:?} frame {f}");
            }
        }
    }

    /// A panel held by its bottom to one on the screen's bottom unfolds to its full height at once (its room was
    /// measured from its top, so it grew by the gap under it each frame, a scroll bar showing).
    #[test]
    fn held_by_its_bottom_unfolds_at_once() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        layout.insert("a".into(), Place { x: 0.5, y: 0.99, ..Default::default() });
        let held = Anchor { to: "a".into(), from: [0.0, 1.0], at: [1.0, 1.0], off: [4.0, 0.0] };
        layout.insert("b".into(), Place { anchor: Some(held), float: true, ..Default::default() });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
        let mut full = None;
        for k in 0..8 {
            let folded = (2..5).contains(&k);
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(k as f64 / 60.0), ..Default::default() };
            egui_pass(&ctx, raw, |ui| {
                m.new_frame();
                let mut ps = PanelState::default();
                let mut p = Panels::new(&m, ui.ctx(), None, &mut layout, &mut ps);
                let a = p.panel("a", None, 240.0, |ui| {
                    ui.label("a");
                });
                let b = p.panel("b", None, 280.0, |ui| {
                    ui.label("heading");
                    if !folded {
                        let h = 26.0;
                        let max = kit::list_height(ui, h, 5);
                        kit::list(
                            ui,
                            &m,
                            "rows",
                            5,
                            Some(0),
                            false,
                            false,
                            h,
                            max,
                            |_| false,
                            |ui, _| {
                                ui.label("row");
                            },
                        );
                    }
                });
                if k > 0 {
                    let (a, b) = (a.unwrap(), b.unwrap());
                    assert!((b.max.y - a.max.y).abs() < 0.5, "frame {k}: {b:?} by {a:?}");
                    if k == 1 {
                        full = Some(b.height());
                    } else if !folded {
                        assert_eq!(Some(b.height()), full, "frame {k}");
                    }
                }
                *m.rects.borrow_mut() = std::mem::take(&mut p.this);
            });
        }
    }

    /// A panel held by its right corner stands right the frame its width changes (a tab of another width).
    #[test]
    fn held_by_the_right_follows_its_width_at_once() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        layout.insert("a".into(), Place { x: 0.5, y: 0.3, ..Default::default() });
        let held = Anchor { to: "a".into(), from: [1.0, 0.0], at: [1.0, 1.0], off: [0.0, 4.0] };
        layout.insert("b".into(), Place { anchor: Some(held), ..Default::default() });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
        for (k, w) in [100.0, 100.0, 100.0, 300.0, 160.0].into_iter().enumerate() {
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(k as f64 * 0.5), ..Default::default() };
            egui_pass(&ctx, raw, |ui| {
                m.new_frame();
                let mut ps = PanelState::default();
                let mut p = Panels::new(&m, ui.ctx(), None, &mut layout, &mut ps);
                let a = p.panel("a", None, 240.0, |ui| {
                    ui.label("a");
                });
                let b = p.panel("b", None, w, |ui| {
                    ui.label("b");
                });
                if k > 0 {
                    let (a, b) = (a.unwrap(), b.unwrap());
                    assert!((b.max.x - a.max.x).abs() < 1.0, "frame {k}: {b:?} under {a:?}");
                }
                *m.rects.borrow_mut() = std::mem::take(&mut p.this);
            });
        }
    }

    /// An old save's dock reads as the anchor that puts the panel in the same place.
    #[test]
    fn docks_read_as_anchors() {
        let t = Rect::from_min_size(pos2(300.0, 500.0), vec2(400.0, 120.0));
        let size = vec2(250.0, 80.0);
        for (gap, dx, right) in [(4.0, 0.0, false), (-0.5, 1.25, false), (6.0, -30.0, true)] {
            let d = crate::config::ModernDock { to: "chat".into(), gap, dx, right };
            let old = pos2(if right { t.max.x } else { t.min.x } + dx, t.min.y - gap - size.y);
            assert_eq!(anchored(&d.anchor(), t, size), old);
        }
        let p: Place = serde_json::from_str(r#"{"dock":{"to":"party","gap":4.0,"dx":0.0}}"#).unwrap();
        assert_eq!(p.anchor, Some(Anchor::on("party", 4.0, 0.0)));
        let saved = serde_json::to_string(&p).unwrap();
        assert!(!saved.contains("dock") && saved.contains("anchor"), "{saved}");
        // A dock on an edge window was never drawn: the panel keeps its place.
        let p: Place = serde_json::from_str(r#"{"x":0.4,"dock":{"to":"timers","gap":4.0,"dx":0.0}}"#).unwrap();
        assert_eq!((p.anchor, p.x), (None, 0.4));
    }

    /// The top bar saved lower: a top-edge tab hangs under it, it takes no clicks outside the editor, the help line
    /// stands by the title's place the frame the title hides, and the editor's window opens under it and moves.
    #[test]
    fn top_bar_lower_down_and_the_editor_window() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        // The bar's first box saved a little lower than its default.
        layout.insert("titlewin".into(), Place { x: 0.01, y: 34.0 / 900.0, ..Default::default() });
        layout.insert("regime".into(), Place { x: 0.3, edge: 1, ..Default::default() });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
        let view = crate::client::hudtop::TopView {
            visible: true,
            alpha: 1.0,
            shown: true,
            title_up: true,
            net_up: true,
            ..Default::default()
        };
        let title_up = std::cell::Cell::new(true);
        let frame = |layout: &mut Layout, editing: bool, t: f64, events: Vec<egui::Event>| {
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = HashMap::new();
            egui_pass(&ctx, raw, |ui| {
                m.new_frame();
                let mut ps = PanelState { chat_font: 14.0, ..Default::default() };
                let mut p = Panels::new(&m, ui.ctx(), None, layout, &mut ps);
                p.editing = editing;
                topbar::draw(&mut p, &crate::client::hudtop::TopView { title_up: title_up.get(), ..view.clone() });
                extras::edge_sample(&mut p, "regime", "Training", true);
                if editing {
                    m.edit.borrow_mut().hide_closed = true;
                    edit::draw(
                        &mut p,
                        &mut true,
                        &mut Default::default(),
                        super::modes::Mode::Exploration,
                        &[],
                        &[],
                        &[],
                    );
                }
                out = p.this.clone();
                *m.rects.borrow_mut() = std::mem::take(&mut p.this);
            });
            out
        };
        let mut t = 0.0;
        let mut rects = HashMap::new();
        for _ in 0..4 {
            t += 0.5;
            rects = frame(&mut layout, false, t, vec![]);
        }
        // The folded top-edge tab hangs under the bar where the bar is.
        let (bar, tab) = (rects["helpwind"], rects["regime"]);
        assert!(bar.min.y > 30.0, "{bar:?}");
        assert!((tab.min.y - bar.max.y).abs() < 1.0, "{tab:?} under {bar:?}");
        // Outside the editor the bar takes no input: a click on it is the world's.
        let on_bar = bar.center();
        t += 0.5;
        frame(&mut layout, false, t, vec![egui::Event::PointerMoved(on_bar)]);
        assert!(!ctx.is_pointer_over_egui(), "the top bar took the pointer");
        // The title hides: the help line stands where the title stood, that same frame.
        let title = rects["titlewin"];
        title_up.set(false);
        t += 0.5;
        let help = frame(&mut layout, false, t, vec![])["helpwind"];
        assert!((help.min.x - title.min.x).abs() < 8.0, "{help:?} at {title:?}");
        title_up.set(true);
        for _ in 0..2 {
            t += 0.5;
            rects = frame(&mut layout, false, t, vec![]);
        }
        // The editor's window opens under the bar, and a drag on its text moves it.
        for _ in 0..3 {
            t += 0.1;
            rects = frame(&mut layout, true, t, vec![]);
        }
        let (bar, ed) = (rects["helpwind"], rects["uiedit"]);
        assert!(ed.min.y >= bar.max.y, "{ed:?} under {bar:?}");
        let mv = |p: Pos2| egui::Event::PointerMoved(p);
        let button = |p: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let from = ed.min + vec2(120.0, 60.0);
        let mut evs = vec![vec![mv(from), button(from, true)]];
        for k in 1..=8 {
            evs.push(vec![mv(from + vec2(-50.0, 200.0) * (k as f32 / 8.0))]);
        }
        evs.push(vec![button(from + vec2(-50.0, 200.0), false)]);
        for _ in 0..3 {
            evs.push(vec![]);
        }
        for e in evs {
            t += 0.05;
            rects = frame(&mut layout, true, t, e);
        }
        let moved = rects["uiedit"].min - ed.min;
        assert!((moved - vec2(-50.0, 200.0)).length() < 2.0, "{moved:?}");
    }

    /// The layout editor joins a panel let go by another's edge, and outside it a drag on the joined panel moves both.
    #[test]
    fn editor_joins_and_groups_move() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
        let mut rects: HashMap<String, Rect> = HashMap::new();
        // One frame: the two panels, then the editor while `editing`; the pointer's events this frame.
        let frame = |layout: &mut Layout, editing: bool, t: f64, events: Vec<egui::Event>| {
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = HashMap::new();
            egui_pass(&ctx, raw, |ui| {
                let mut ps = PanelState { chat_font: 14.0, ..Default::default() };
                let mut p = Panels::new(&m, ui.ctx(), None, layout, &mut ps);
                p.editing = editing;
                for id in ["cast", "countdown"] {
                    p.panel(id, None, 220.0, |ui| {
                        ui.label(id);
                    });
                }
                if editing {
                    m.edit.borrow_mut().hide_closed = true;
                    edit::draw(
                        &mut p,
                        &mut true,
                        &mut Default::default(),
                        super::modes::Mode::Exploration,
                        &[],
                        &[],
                        &[],
                    );
                }
                out = p.this.clone();
                *m.rects.borrow_mut() = std::mem::take(&mut p.this);
            });
            out
        };
        let mv = |p: Pos2| egui::Event::PointerMoved(p);
        let button = |p: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut t = 0.0;
        for _ in 0..3 {
            t += 0.1;
            rects = frame(&mut layout, true, t, vec![]);
        }
        let (cast, cd) = (rects["cast"], rects["countdown"]);
        // Grab the countdown and bring its top to 6 points under the cast bar's bottom, left edges 5 apart.
        let grab = cd.center();
        let target = pos2(cast.min.x + 5.0 + (grab.x - cd.min.x), cast.max.y + 6.0 + (grab.y - cd.min.y));
        let mut evs = vec![vec![mv(grab), button(grab, true)]];
        for k in 1..=6 {
            evs.push(vec![mv(grab + (target - grab) * (k as f32 / 6.0))]);
        }
        evs.push(vec![button(target, false)]);
        for e in evs {
            t += 0.05;
            rects = frame(&mut layout, true, t, e);
        }
        let a = layout.get("countdown").and_then(|p| p.anchor.clone()).expect("joined");
        assert_eq!((a.to.as_str(), a.from, a.at), ("cast", [0.0, 0.0], [0.0, 1.0]));
        for _ in 0..2 {
            t += 0.1;
            rects = frame(&mut layout, false, t, vec![]);
        }
        let (cast, cd) = (rects["cast"], rects["countdown"]);
        assert!((cd.min.x - cast.min.x).abs() < 0.5 && (cd.min.y - (cast.max.y + 4.0)).abs() < 0.5, "{cast:?} {cd:?}");
        // Out of the editor, dragging the countdown moves the cast bar with it.
        let grab = cd.center();
        let to = grab + vec2(120.0, 40.0);
        let mut evs = vec![vec![mv(grab), button(grab, true)]];
        for k in 1..=6 {
            evs.push(vec![mv(grab + (to - grab) * (k as f32 / 6.0))]);
        }
        evs.push(vec![button(to, false)]);
        evs.push(vec![]);
        for e in evs {
            t += 0.05;
            rects = frame(&mut layout, false, t, e);
        }
        assert!((rects["cast"].min.x - cast.min.x - 120.0).abs() < 2.0, "{:?} from {cast:?}", rects["cast"]);
        assert!((rects["countdown"].min.y - (rects["cast"].max.y + 4.0)).abs() < 0.5);
        assert!(layout.get("countdown").and_then(|p| p.anchor.as_ref()).is_some());
    }

    /// An edge window (the Timers' recasts) let go in the editor with its edge by a panel's is held to it, and out of
    /// the editor it follows that panel.
    #[test]
    fn editor_joins_an_edge_window() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        layout.insert("where".into(), Place { x: 0.3, y: 0.5, ..Default::default() });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
        let frame = |layout: &mut Layout, editing: bool, t: f64, events: Vec<egui::Event>| {
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = HashMap::new();
            egui_pass(&ctx, raw, |ui| {
                let mut ps = PanelState { chat_font: 14.0, ..Default::default() };
                let mut p = Panels::new(&m, ui.ctx(), None, layout, &mut ps);
                p.editing = editing;
                extras::edge_window(&mut p, "timers_recasts", 200.0, false, false, "Recasts", |ui, _, _, _| {
                    ui.label("Berserk");
                    false
                });
                p.panel("where", None, 220.0, |ui| {
                    ui.label("West Ronfaure");
                });
                if editing {
                    m.edit.borrow_mut().hide_closed = true;
                    edit::draw(
                        &mut p,
                        &mut true,
                        &mut Default::default(),
                        super::modes::Mode::Exploration,
                        &[],
                        &[],
                        &[],
                    );
                }
                out = p.this.clone();
                *m.rects.borrow_mut() = std::mem::take(&mut p.this);
            });
            out
        };
        let mv = |p: Pos2| egui::Event::PointerMoved(p);
        let button = |p: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut t = 0.0;
        let mut rects = HashMap::new();
        for _ in 0..3 {
            t += 0.1;
            rects = frame(&mut layout, true, t, vec![]);
        }
        let (wh, rc) = (rects["where"], rects["timers_recasts"]);
        // Its left edge 6 points right of the location's right edge, tops 5 apart.
        let grab = rc.center();
        let target = pos2(wh.max.x + 6.0 + (grab.x - rc.min.x), wh.min.y + 5.0 + (grab.y - rc.min.y));
        let mut evs = vec![vec![mv(grab), button(grab, true)]];
        for k in 1..=8 {
            evs.push(vec![mv(grab + (target - grab) * (k as f32 / 8.0))]);
        }
        evs.push(vec![button(target, false)]);
        for e in evs {
            t += 0.05;
            rects = frame(&mut layout, true, t, e);
        }
        // Held by its left edge to the location's right edge (the nearest of the three alignments).
        let a = layout.get("timers_recasts").and_then(|p| p.anchor.clone()).expect("joined");
        assert_eq!((a.to.as_str(), a.from[0], a.at[0], a.from[1]), ("where", 0.0, 1.0, a.at[1]));
        let held = |rects: &HashMap<String, Rect>| {
            let (wh, rc) = (rects["where"], rects["timers_recasts"]);
            let y = |r: Rect| r.min.y + a.at[1] * r.height();
            (rc.min.x - (wh.max.x + 4.0)).abs() < 0.5 && (y(rc) - y(wh)).abs() < 0.5
        };
        for _ in 0..3 {
            t += 0.1;
            rects = frame(&mut layout, false, t, vec![]);
        }
        assert!(held(&rects), "{:?} {:?}", rects["where"], rects["timers_recasts"]);
        // The location panel moved: the recasts follow.
        layout.get_mut("where").unwrap().y = 0.3;
        for _ in 0..2 {
            t += 0.1;
            rects = frame(&mut layout, false, t, vec![]);
        }
        assert!(held(&rects), "{:?} {:?}", rects["where"], rects["timers_recasts"]);
        // Out of the editor a drag on the recasts moves the group: the location panel, and the recasts with it.
        let before = rects["where"];
        let grab = rects["timers_recasts"].center();
        let to = grab + vec2(100.0, 50.0);
        let mut evs = vec![vec![mv(grab), button(grab, true)]];
        for k in 1..=6 {
            evs.push(vec![mv(grab + (to - grab) * (k as f32 / 6.0))]);
        }
        evs.push(vec![button(to, false)]);
        evs.push(vec![]);
        for e in evs {
            t += 0.05;
            rects = frame(&mut layout, false, t, e);
        }
        let moved = rects["where"].min - before.min;
        assert!((moved - vec2(100.0, 50.0)).length() < 12.0, "{moved:?}");
        assert!(held(&rects), "{:?} {:?}", rects["where"], rects["timers_recasts"]);
        assert!(layout.get("timers_recasts").and_then(|p| p.anchor.as_ref()).is_some());
    }

    /// A panel dropped on another's title band in the editor becomes its tab: the group shows one at a time at the
    /// host's place, a click on a tab switches, and a right click on the tab in the editor takes it out again.
    #[test]
    fn editor_merges_tabs() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
        let frame = |layout: &mut Layout, editing: bool, t: f64, events: Vec<egui::Event>| {
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = HashMap::new();
            egui_pass(&ctx, raw, |ui| {
                m.new_frame();
                let mut ps = PanelState { chat_font: 14.0, ..Default::default() };
                let mut p = Panels::new(&m, ui.ctx(), None, layout, &mut ps);
                p.editing = editing;
                for id in ["cast", "countdown"] {
                    p.panel(id, None, 220.0, |ui| {
                        ui.label(id);
                    });
                }
                if editing {
                    m.edit.borrow_mut().hide_closed = true;
                    edit::draw(
                        &mut p,
                        &mut true,
                        &mut Default::default(),
                        super::modes::Mode::Exploration,
                        &[],
                        &[],
                        &[],
                    );
                }
                out = p.this.clone();
                *m.rects.borrow_mut() = std::mem::take(&mut p.this);
            });
            out
        };
        let mv = |p: Pos2| egui::Event::PointerMoved(p);
        let button = |p: Pos2, pressed: bool, b: egui::PointerButton| egui::Event::PointerButton {
            pos: p,
            button: b,
            pressed,
            modifiers: Default::default(),
        };
        let left = egui::PointerButton::Primary;
        let mut t = 0.0;
        let mut rects = HashMap::new();
        for _ in 0..3 {
            t += 0.1;
            rects = frame(&mut layout, true, t, vec![]);
        }
        let (cast, cd) = (rects["cast"], rects["countdown"]);
        let grab = cd.center();
        let to = pos2(cast.center().x, cast.min.y + 10.0);
        let mut evs = vec![vec![mv(grab), button(grab, true, left)]];
        for k in 1..=6 {
            evs.push(vec![mv(grab + (to - grab) * (k as f32 / 6.0))]);
        }
        evs.push(vec![button(to, false, left)]);
        for e in evs {
            t += 0.05;
            frame(&mut layout, true, t, e);
        }
        assert_eq!(layout.get("countdown").and_then(|p| p.tab.clone()).as_deref(), Some("cast"));
        // Out of the editor one shows, the host first, with a tab for each.
        for _ in 0..3 {
            t += 0.1;
            rects = frame(&mut layout, false, t, vec![]);
        }
        assert!(rects.contains_key("cast") && !rects.contains_key("countdown"));
        let tabs = m.tab_rects.borrow().clone();
        assert_eq!(tabs.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(), ["cast", "countdown"]);
        let at = tabs[1].2.center();
        for e in [vec![mv(at), button(at, true, left)], vec![button(at, false, left)], vec![], vec![]] {
            t += 0.05;
            rects = frame(&mut layout, false, t, e);
        }
        assert!(rects.contains_key("countdown"), "{rects:?}");
        assert!((rects["countdown"].min - cast.min).length() < 1.0);
        // In the editor a right click on its tab takes it out.
        for _ in 0..3 {
            t += 0.1;
            frame(&mut layout, true, t, vec![]);
        }
        let at = m.tab_rects.borrow().iter().find(|t| t.1 == "countdown").unwrap().2.center();
        let right = egui::PointerButton::Secondary;
        for e in [vec![mv(at), button(at, true, right)], vec![button(at, false, right)], vec![]] {
            t += 0.05;
            frame(&mut layout, true, t, e);
        }
        assert_eq!(layout.get("countdown").and_then(|p| p.tab.clone()), None);
    }

    /// Edge windows follow the panels' rules: one dropped on another's title becomes its tab (the host leaves its
    /// edge), a panel joins the group, and a drag on the group out of the editor moves what is held to it.
    #[test]
    fn edge_windows_tab_and_anchor() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        layout.insert("timers_recasts".into(), Place { x: 0.05, y: 0.2, float: true, ..Default::default() });
        layout.insert("timers_buffs".into(), Place { x: 0.0, y: 0.6, ..Default::default() });
        layout.insert("cast".into(), Place { x: 0.5, y: 0.5, ..Default::default() });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
        let frame = |layout: &mut Layout, editing: bool, t: f64, events: Vec<egui::Event>| {
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = HashMap::new();
            egui_pass(&ctx, raw, |ui| {
                m.new_frame();
                let mut ps = PanelState { chat_font: 14.0, ..Default::default() };
                let mut p = Panels::new(&m, ui.ctx(), None, layout, &mut ps);
                p.editing = editing;
                for (key, row) in [("timers_recasts", "Berserk"), ("timers_buffs", "Protect")] {
                    extras::edge_window(&mut p, key, 200.0, false, false, key, |ui, _, _, _| {
                        ui.label(row);
                        ui.add_space(40.0);
                        false
                    });
                }
                p.panel("cast", None, 220.0, |ui| {
                    ui.label("Cure");
                });
                if editing {
                    m.edit.borrow_mut().hide_closed = true;
                    edit::draw(
                        &mut p,
                        &mut true,
                        &mut Default::default(),
                        super::modes::Mode::Exploration,
                        &[],
                        &[],
                        &[],
                    );
                }
                out = p.this.clone();
                *m.rects.borrow_mut() = std::mem::take(&mut p.this);
            });
            out
        };
        let mv = |p: Pos2| egui::Event::PointerMoved(p);
        let button = |p: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut t = 0.0;
        let mut drag = |layout: &mut Layout, editing: bool, from: Pos2, to: Pos2| {
            let mut evs = vec![vec![mv(from), button(from, true)]];
            for k in 1..=8 {
                evs.push(vec![mv(from + (to - from) * (k as f32 / 8.0))]);
            }
            evs.push(vec![button(to, false)]);
            evs.push(vec![]);
            let mut rects = HashMap::new();
            for e in evs {
                t += 0.05;
                rects = frame(layout, editing, t, e);
            }
            for _ in 0..3 {
                t += 0.1;
                rects = frame(layout, editing, t, vec![]);
            }
            rects
        };
        let rects = drag(&mut layout, true, pos2(-100.0, -100.0), pos2(-100.0, -100.0));
        assert!(m.drawers.borrow().contains("timers_buffs"));
        // The buffs dropped on the recasts' title: a tab of theirs, and the recasts stand free.
        let (rc, bf) = (rects["timers_recasts"], rects["timers_buffs"]);
        let rects = drag(&mut layout, true, bf.center(), pos2(rc.center().x, rc.min.y + 10.0));
        assert_eq!(layout.get("timers_buffs").and_then(|p| p.tab.clone()).as_deref(), Some("timers_recasts"));
        assert!(layout.get("timers_recasts").is_some_and(|p| p.float && p.anchor.is_none()));
        // The cast bar joined by its left edge to the group's right edge, tops 5 apart.
        let (rc, cast) = (rects["timers_recasts"], rects["cast"]);
        let grab = cast.center();
        let to = pos2(rc.max.x + 6.0 + (grab.x - cast.min.x), rc.min.y + 5.0 + (grab.y - cast.min.y));
        drag(&mut layout, true, grab, to);
        let a = layout.get("cast").and_then(|p| p.anchor.clone()).expect("joined");
        assert_eq!((a.to.as_str(), a.from[0], a.at[0]), ("timers_recasts", 0.0, 1.0));
        // Out of the editor: one tab shows, and a drag on it moves the group, the cast bar with it.
        let rects = drag(&mut layout, false, pos2(-100.0, -100.0), pos2(-100.0, -100.0));
        assert!(rects.contains_key("timers_recasts") && !rects.contains_key("timers_buffs"), "{rects:?}");
        let tabs: Vec<String> = m.tab_rects.borrow().iter().map(|t| t.1.clone()).collect();
        assert_eq!(tabs, ["timers_recasts", "timers_buffs"]);
        let (rc, cast) = (rects["timers_recasts"], rects["cast"]);
        let grab = pos2(rc.center().x, rc.max.y - 20.0);
        let rects = drag(&mut layout, false, grab, grab + vec2(150.0, 60.0));
        let moved = rects["timers_recasts"].min - rc.min;
        assert!((moved - vec2(150.0, 60.0)).length() < 12.0, "{moved:?}");
        assert!(((rects["cast"].min - cast.min) - moved).length() < 1.0, "{:?} {cast:?}", rects["cast"]);
        // Dragged to the left edge the group of edge windows is held there as one, on its frame; pulled off, free again.
        let rc = rects["timers_recasts"];
        let grab = pos2(rc.center().x, rc.max.y - 20.0);
        let rects = drag(&mut layout, false, grab, grab - vec2(rc.min.x + 30.0, 0.0));
        assert!(
            layout.get("timers_recasts").is_some_and(|p| !p.float && p.x == 0.0),
            "{:?}",
            layout.get("timers_recasts")
        );
        let rc = rects["timers_recasts"];
        assert_eq!(rc.min.x, 0.0);
        let tabs: Vec<String> = m.tab_rects.borrow().iter().map(|t| t.1.clone()).collect();
        assert_eq!(tabs, ["timers_recasts", "timers_buffs"]);
        // Along the edge it slides; off it, it stands free where it is let go.
        let grab = pos2(rc.center().x, rc.max.y - 20.0);
        let rects = drag(&mut layout, false, grab, grab + vec2(0.0, 40.0));
        assert!((rects["timers_recasts"].min.y - rc.min.y - 40.0).abs() < 2.0, "{:?} {rc:?}", rects["timers_recasts"]);
        assert_eq!(rects["timers_recasts"].min.x, 0.0);
        drag(&mut layout, false, grab + vec2(0.0, 40.0), grab + vec2(300.0, 40.0));
        assert!(layout.get("timers_recasts").is_some_and(|p| p.float), "{:?}", layout.get("timers_recasts"));
        let b = layout.get_mut("timers_buffs").unwrap();
        (b.tab, b.float, b.x, b.y) = (None, true, 0.3, 0.5);
        let rects = drag(&mut layout, false, pos2(-100.0, -100.0), pos2(-100.0, -100.0));
        let bf = rects["timers_buffs"];
        let grab = pos2(bf.center().x, bf.max.y - 20.0);
        drag(&mut layout, false, grab, grab - vec2(bf.min.x + 30.0, 0.0));
        assert!(layout.get("timers_buffs").is_some_and(|p| !p.float && p.x == 0.0), "{:?}", layout.get("timers_buffs"));
        // In the editor the recasts dropped on the held buffs' title: a tab of theirs, and the buffs stay held.
        let rects = drag(&mut layout, true, pos2(-100.0, -100.0), pos2(-100.0, -100.0));
        let (rc, bf) = (rects["timers_recasts"], rects["timers_buffs"]);
        // (Pressed left of the editor's window.)
        drag(&mut layout, true, pos2(rc.min.x + 20.0, rc.center().y), pos2(bf.center().x, bf.min.y + 10.0));
        assert_eq!(layout.get("timers_recasts").and_then(|p| p.tab.clone()).as_deref(), Some("timers_buffs"));
        assert!(layout.get("timers_buffs").is_some_and(|p| !p.float && p.x == 0.0), "{:?}", layout.get("timers_buffs"));
        let rects = drag(&mut layout, false, pos2(-100.0, -100.0), pos2(-100.0, -100.0));
        assert_eq!(rects["timers_buffs"].min.x, 0.0, "{rects:?}");
    }

    /// Outside the world (the select screen) a window of a theme with open animations opens all the way: its clock moves
    /// on with the frames.
    #[test]
    fn lobby_windows_open_in_an_animated_theme() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let mut m = Modern::new(&ctx);
        let mut opened = 0.0;
        for k in 1..=20 {
            let raw = egui::RawInput { time: Some(k as f64 * 0.05), ..Default::default() };
            egui_pass(&ctx, raw, |ui| {
                m.follow_config_theme(ui.ctx(), "Neon", None);
                assert!(m.theme.look.anim > 0.0);
                let mut layout = Layout::new();
                let mut ps = PanelState { chat_font: 14.0, ..Default::default() };
                let mut p = Panels::new(&m, ui.ctx(), None, &mut layout, &mut ps);
                p.focus = Some("select");
                opened = p.opened("select");
            });
        }
        assert!(opened > 0.99, "{opened}");
    }

    /// A frame faded out leaves nothing showing, in every border style (the top bar's fade: the neon brackets stayed).
    #[test]
    fn faded_frames_vanish() {
        fn colours(s: &Shape, out: &mut Vec<Color32>) {
            match s {
                Shape::Vec(v) => v.iter().for_each(|s| colours(s, out)),
                Shape::Mesh(m) => out.extend(m.vertices.iter().map(|v| v.color)),
                Shape::Rect(r) => out.extend([r.fill, r.stroke.color]),
                Shape::LineSegment { stroke, .. } => out.push(stroke.color),
                Shape::Path(p) => {
                    out.push(p.fill);
                    if let egui::epaint::ColorMode::Solid(c) = p.stroke.color {
                        out.push(c);
                    }
                }
                Shape::Circle(c) => out.extend([c.fill, c.stroke.color]),
                Shape::Noop => {}
                other => panic!("not faded: {other:?}"),
            }
        }
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let mut m = Modern::new(&ctx);
        let r = Rect::from_min_size(pos2(100.0, 100.0), vec2(300.0, 46.0));
        for theme in ["Neon", "Bronze"] {
            egui_pass(&ctx, egui::RawInput::default(), |ui| m.follow_config_theme(ui.ctx(), theme, None));
            for style in borders::Style::ALL {
                m.border_style.set(style);
                let mut c = Vec::new();
                colours(&paint::faded(borders::window(&m, "window_normal", r), 0.0), &mut c);
                assert!(c.iter().all(|c| c.a() == 0), "{theme} {style:?}: {c:?}");
            }
        }
    }

    /// A group moves as one: dragging any panel in it moves the panel at its root.
    #[test]
    fn groups_move_by_their_root() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput::default(), |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 500.0))),
            ..Default::default()
        };
        egui_pass(&ctx, raw, |ui| {
            let mut ps = PanelState { chat_font: 14.0, ..Default::default() };
            let mut p = Panels::new(&m, ui.ctx(), None, &mut layout, &mut ps);
            assert_eq!(p.root("combat"), "chat");
            assert_eq!(p.root("chat"), "chat");
            assert!(p.rests_on("combat", "chat"));
            let before = p.place("chat");
            p.translate("chat", vec2(100.0, -50.0));
            let after = p.place("chat");
            assert!((after.x - before.x - 0.1).abs() < 1e-4);
            assert!((after.b - before.b + 0.1).abs() < 1e-4);
            // A right-placed panel stays placed from the right.
            p.translate("command", vec2(-2000.0, 0.0));
            assert!(p.place("command").x < 0.0);
        });
    }

    /// A docked panel whose contents grow or shrink keeps its bottom on the panel it sits on the same frame (the item
    /// info moving between a long and a short item stood a frame too high or too low).
    #[test]
    fn docked_panel_keeps_its_bottom_as_it_resizes() {
        let ctx = egui::Context::default();
        let side = Some(16384);
        egui_pass(&ctx, egui::RawInput { max_texture_side: side, ..Default::default() }, |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        let mut bottoms = Vec::new();
        for (f, n) in [12usize, 12, 12, 2, 2, 12, 12, 1, 7].into_iter().enumerate() {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
                time: Some(f as f64 * 0.1),
                max_texture_side: side,
                ..Default::default()
            };
            let mut info = None;
            egui_pass(&ctx, raw, |ui| {
                let ctx = ui.ctx();
                let mut ps = PanelState { chat_font: 14.0, ..Default::default() };
                let mut p = Panels::new(&m, ctx, None, &mut layout, &mut ps);
                let combat = p.panel("combat", None, 200.0, |ui| {
                    ui.label("Attack");
                });
                info = p
                    .panel("iteminfo", None, 420.0, |ui| {
                        for k in 0..n {
                            ui.label(format!("line {k}"));
                        }
                    })
                    .zip(combat);
                *m.rects.borrow_mut() = std::mem::take(&mut p.this);
            });
            // Frame 0 has egui's default screen.
            if f > 0 {
                let (r, under) = info.unwrap();
                bottoms.push((r.max.y, under.min.y));
            }
        }
        let gap = -default_place("iteminfo").anchor.unwrap().off[1];
        for (bottom, under) in bottoms {
            assert!((bottom - (under - gap)).abs() < 0.5, "bottom {bottom} on {under}");
        }
    }
    /// A mod's place (ui.native.place): the panel at its top left (window pixels; negative from the right edge),
    /// scaled about it, and back where it was once released.
    #[test]
    fn mod_placed_panel_moves_and_scales() {
        let ctx = egui::Context::default();
        let side = Some(16384);
        egui_pass(&ctx, egui::RawInput { max_texture_side: side, ..Default::default() }, |_| {});
        let m = Modern::new(&ctx);
        let mut layout = Layout::new();
        let place =
            |x, scale| super::super::lua::Placed { x: Some(x), y: Some(100.0), scale, alpha: 1.0, origin: (0.0, 0.0) };
        let mut seen = Vec::new();
        // Frame 0 has egui's default screen.
        let corner = super::super::lua::Placed { origin: (1.0, 1.0), ..place(200.0, 2.0) };
        for (f, placed) in [
            None,
            None,
            Some(place(200.0, 1.0)),
            Some(place(200.0, 2.0)),
            Some(place(200.0, 2.0)),
            Some(place(-400.0, 1.0)),
            None,
            Some(corner),
            Some(corner),
        ]
        .into_iter()
        .enumerate()
        {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
                time: Some(f as f64 * 0.1),
                max_texture_side: side,
                ..Default::default()
            };
            egui_pass(&ctx, raw, |ui| {
                let ctx = ui.ctx();
                let placed = placed.map(|p| HashMap::from([("focus".to_string(), p)])).unwrap_or_default();
                let mut ps = PanelState { chat_font: 14.0, ..Default::default() };
                let mut p = Panels::new(&m, ctx, None, &mut layout, &mut ps);
                p.placed = placed;
                seen.push(p.panel("focus", None, 200.0, |ui| {
                    ui.label("Focus");
                }));
                *m.rects.borrow_mut() = std::mem::take(&mut p.this);
            });
        }
        let r: Vec<Rect> = seen.into_iter().skip(1).map(Option::unwrap).collect();
        let ppp = ctx.pixels_per_point();
        assert!((r[1].min - pos2(200.0 / ppp, 100.0 / ppp)).length() < 0.5, "{:?}", r[1]);
        // Twice the size from the same top left.
        assert!(
            (r[3].min - r[1].min).length() < 0.5 && (r[3].width() - 2.0 * r[1].width()).abs() < 1.0,
            "{:?} {:?}",
            r[1],
            r[3]
        );
        assert!((r[4].min.x - (1280.0 - 400.0 / ppp)).abs() < 0.5, "{:?}", r[4]);
        // Released: its place again, at its size.
        assert!(
            (r[5].min - r[0].min).length() < 0.5 && (r[5].width() - r[0].width()).abs() < 0.5,
            "{:?} {:?}",
            r[0],
            r[5]
        );
        // Scaled about its bottom right: that corner stays.
        assert!(
            (r[7].max - r[1].max).length() < 0.5 && (r[7].width() - 2.0 * r[1].width()).abs() < 1.0,
            "{:?} {:?}",
            r[1],
            r[7]
        );
    }

    /// Mods' sprites keep the pack's logical size, with their pixels; frames take their colours; released, the
    /// pack's again.
    #[test]
    fn skin_replaces_and_gives_back() {
        let ctx = egui::Context::default();
        egui_pass(&ctx, egui::RawInput { max_texture_side: Some(16384), ..Default::default() }, |_| {});
        let m = Modern::new(&ctx);
        let base = m.art.sprite("gauges/hp_full").unwrap();
        let img = std::sync::Arc::new((64u32, 8u32, vec![255u8; 64 * 8 * 4]));
        let red = egui::Color32::from_rgb(200, 0, 0);
        m.art.set_skin(
            &ctx,
            &[("gauges/hp_full".into(), ("test hp".into(), img))],
            &[("window_normal".into(), None, Some(red), None)],
        );
        let s = m.art.sprite("gauges/hp_full").unwrap();
        assert_ne!(s.tex, base.tex);
        assert_eq!((s.size, s.margins), (base.size, base.margins));
        assert_eq!(s.px, 64.0 / base.size.x);
        assert_eq!(m.art.frame("window_normal").unwrap().gradient[0], red);
        m.art.set_skin(&ctx, &[], &[]);
        assert_eq!(m.art.sprite("gauges/hp_full").unwrap().tex, base.tex);
        m.theme.set_skin(HashMap::from([("gold".to_string(), red)]));
        assert_eq!(m.theme.color("gold"), red);
    }
}
