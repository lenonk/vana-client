//! The modern chat window: the log's lines in their colours (in-line codes applied as the font does), filter tabs,
//! timestamps as the log has them, the chat line while typing, the kaipage arrow while a message waits for a key, and
//! its settings (the font size) behind the button at the tabs' right. It grows and shrinks by the retail log's rule
//! (logwin::LogAnim) on its rows.

use super::super::combat::is_battle;
use super::super::{World, cfgapply, event, fep};
use super::{Modern, Panels, Show, chatsel, paint};
use crate::dat::font::{CODE_BASE, code_table};
use egui::epaint::RectShape;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, CornerRadius, FontId, Id, Order, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

/// The tabs: retail's full log's (FUN_10138700 / FUN_101299f0; MODLOG "The full log's tabs"): every line, then each
/// channel's chat modes, our echo with the others' (Shout with Yell, Party with the trusts').
pub const TABS: [(&str, &[u8]); 11] = [
    ("All", &[]),
    ("Say", &[1, 9]),
    ("Tell", &[4, 12]),
    ("Party", &[5, 13, 0xd2]),
    ("Linkshell", &[6, 14]),
    ("Linkshell 2", &[0xd5, 0xd6]),
    ("Assist E", &[0xdd, 0xde]),
    ("Assist J", &[0xdb, 0xdc]),
    ("Unity", &[0xd3, 0xd4]),
    ("Shout", &[2, 10, 3, 11]),
    // Ours: the battle messages alone (BattleMod / rChat style; not retail).
    ("Battle", &[]),
];
const BATTLE_TAB: u8 = 10;

/// Whether tab `i` is in the tab row: All always, the others unless the settings hide them (by name).
fn tab_shown(hidden: &[String], i: usize) -> bool {
    i == 0 || TABS.get(i).is_some_and(|t| !hidden.iter().any(|h| h == t.0))
}

/// The tabs that fit in `room` from their widths (index, width), in order, 3 apart; the open tab always among them
/// (the ones before it give way from the end).
fn fitting(tabs: &[(usize, f32)], open: usize, room: f32) -> Vec<(usize, f32)> {
    let mut out: Vec<(usize, f32)> = Vec::new();
    let mut x = 0.0;
    for &(i, w) in tabs {
        if x + w > room {
            break;
        }
        out.push((i, w));
        x += w + 3.0;
    }
    if !out.iter().any(|t| t.0 == open)
        && let Some(&t) = tabs.iter().find(|t| t.0 == open)
    {
        while !out.is_empty() && out.iter().map(|t| t.1 + 3.0).sum::<f32>() + t.1 > room {
            out.pop();
        }
        out.push(t);
    }
    out
}

/// A line of this mode shows on tab `tab`; All leaves the battle lines out when `battle_in_all` is off.
fn shows(tab: u8, mode: u16, battle_in_all: bool) -> bool {
    match tab {
        0 => battle_in_all || !is_battle(mode),
        BATTLE_TAB => is_battle(mode),
        _ => TABS.get(tab as usize).is_some_and(|t| mode < 0x100 && t.1.contains(&(mode as u8))),
    }
}
/// Lines kept in the window's scroll.
const KEEP: usize = 300;
/// The default room: most of the screen's width (the user's arrangement), eight or nine lines.
fn default_room(ctx: &egui::Context) -> Vec2 {
    vec2(ctx.content_rect().width() * 0.8715, 174.0)
}
/// The font sizes the settings offer.
const FONT_SIZES: std::ops::RangeInclusive<f32> = 10.0..=32.0;
/// The tab row's height and the gap under it.
const TAB_H: f32 = 26.0;
/// How far the chat line's box reaches over its row, above and below.
const LINE_PAD: f32 = 5.0;
/// How far the chat line's channel tab stands over the box's top edge.
const TAB_RISE: f32 = TAB_H - 3.0;
const GAP: f32 = 4.0;

/// An FFXI colour (b, g, r, a at 0x80 = 1.0).
pub fn colour(c: [u8; 4]) -> Color32 {
    let k = |v: u8| (v as u32 * 2).min(255) as u8;
    Color32::from_rgba_unmultiplied(k(c[2]), k(c[1]), k(c[0]), k(c[3]))
}

/// The colours of `1e 00..10` (FFXiMain's table; 0 = the line's).
fn codes() -> &'static [u32; 17] {
    static T: crate::dat::DllTable<[u32; 17]> = crate::dat::DllTable::new();
    T.get(|dll| crate::dat::tables::code_colours(dll).unwrap_or_default())
}

/// The space a chat icon takes in a laid-out line.
const ICON_SPACE: &str = "\u{2003}";

/// A line's chat icons over the spaces line_job left for them, in order.
fn icons(painter: &egui::Painter, m: &Modern, line: &str, g: &egui::Galley, at: egui::Pos2) {
    let ks: Vec<usize> = line.chars().filter_map(super::super::chaticons::index).collect();
    if ks.is_empty() {
        return;
    }
    let spaces = g.text().chars().enumerate().filter(|(_, c)| *c == '\u{2003}').map(|(i, _)| i);
    for (k, i) in ks.into_iter().zip(spaces) {
        let r = g.pos_from_cursor(egui::text::CCursor::new(i));
        let h = r.height() * 0.9;
        let Some(t) = m.chat_icon(painter.ctx(), k) else { continue };
        let (w, ih) = super::super::chaticons::get(k).map_or((1, 1), |(w, h, _)| (w, h.max(1)));
        let rect =
            Rect::from_min_size(pos2(at.x + r.min.x, at.y + r.center().y - h / 2.0), vec2(h * w as f32 / ih as f32, h));
        painter.image(t, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
}

/// A log line as coloured runs after its timestamp: `1e xx` sets the colour (the 17-entry table below 0x11, the colour
/// ids above, 0 the line's), `1f xx` a mode's colour; the auto-translate brackets are green / red braces.
pub fn line_job(stamp: (&str, Color32), line: &str, base: [u8; 4], font: &FontId, wrap: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    // The timestamp in the monospace face (its digits keep their columns), a little smaller to sit with the text.
    if !stamp.0.is_empty() {
        job.append(stamp.0, 0.0, TextFormat::simple(FontId::monospace(font.size * 0.9), stamp.1));
    }
    let mut cur = base;
    let mut run = String::new();
    let flush = |job: &mut LayoutJob, run: &mut String, c: [u8; 4]| {
        if !run.is_empty() {
            job.append(run, 0.0, TextFormat::simple(font.clone(), colour(c)));
            run.clear();
        }
    };
    for ch in line.chars() {
        let cp = ch as u32;
        if (CODE_BASE..CODE_BASE + 0x200).contains(&cp) {
            flush(&mut job, &mut run, cur);
            let (kind, xx) = (((cp - CODE_BASE) >> 8) as usize, ((cp - CODE_BASE) & 0xff) as usize);
            let c = match (kind, xx) {
                (0, 0..0x11) => codes()[xx].to_le_bytes(),
                _ => code_table(kind, xx),
            };
            cur = if kind == 0 && c == [0; 4] { base } else { [c[0], c[1], c[2], base[3]] };
            continue;
        }
        match ch {
            '\u{E008}' | '\u{E009}' => {
                flush(&mut job, &mut run, cur);
                let (t, c) = if ch == '\u{E008}' {
                    ("{", Color32::from_rgb(0x50, 0xd0, 0x50))
                } else {
                    ("}", Color32::from_rgb(0xe0, 0x50, 0x50))
                };
                job.append(t, 0.0, TextFormat::simple(font.clone(), c));
            }
            // A mod's chat icon: an em space it is painted over (icons below).
            c if super::super::chaticons::index(c).is_some() => {
                flush(&mut job, &mut run, cur);
                job.append(ICON_SPACE, 0.0, TextFormat::simple(font.clone(), Color32::TRANSPARENT));
            }
            // The game's glyphs as Unicode; the other private-use characters have no face here.
            c => run.extend(crate::dat::font::plain_char(c)),
        }
    }
    flush(&mut job, &mut run, cur);
    job
}

/// The tab row at the window's fade, the settings button at its right: the button's rect and whether it was clicked.
/// The tabs the settings hide are left out, and those past the button too (the open one stays).
fn tabs(ui: &mut Ui, m: &Modern, alpha: f32, unread: &[u32; 11], hidden: &[String]) -> (Rect, bool) {
    let tab = m.chat_tab.get();
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), TAB_H), Sense::hover());
    let font = FontId::proportional(m.theme.small);
    let mut x = row.min.x;
    // The tabs on a baseline up to the settings button; the open one painted last, over the baseline.
    let end = row.max.x - row.height() - 4.0;
    super::tabs::baseline(ui.painter(), m, Rect::from_min_max(row.min, pos2(end, row.min.y + super::tabs::H)), alpha);
    let widths: Vec<(usize, f32)> = (0..TABS.len())
        .filter(|&i| tab_shown(hidden, i))
        .map(|i| (i, super::tabs::width(ui, TABS[i].0, &font, 56.0)))
        .collect();
    let mut open_tab = None;
    for (i, w) in fitting(&widths, tab as usize, end - row.min.x) {
        let name = TABS[i].0;
        let r = Rect::from_min_size(pos2(x, row.min.y), vec2(w, super::tabs::H));
        x = r.max.x + 3.0;
        let resp = ui.interact(r, ui.scope_id().with(("chat tab", i)), Sense::click());
        let state = super::tabs::State { open: i == tab as usize, hover: resp.hovered(), cursor: false };
        if state.open {
            open_tab = Some((r, name));
        } else {
            super::tabs::paint(ui.painter(), m, r, name, &font, state, alpha);
        }
        // New lines since the tab was last shown: a count on its corner.
        if let Some(&k) = unread.get(i).filter(|&&k| k > 0 && i != tab as usize) {
            let text = if k > 9 { "9+".to_string() } else { k.to_string() };
            let f = FontId::proportional(m.theme.small * 0.8);
            let tw = ui.fonts_mut(|fs| fs.layout_no_wrap(text.clone(), f.clone(), Color32::WHITE).size().x);
            let b = Rect::from_center_size(pos2(r.max.x - 5.0, r.min.y + 3.0), vec2((tw + 8.0).max(15.0), 15.0));
            ui.painter().rect_filled(b, 7.5, m.theme.color("gold").gamma_multiply(alpha));
            ui.painter().text(
                b.center(),
                egui::Align2::CENTER_CENTER,
                text,
                f,
                m.theme.color("badge_text").gamma_multiply(alpha),
            );
        }
        if resp.clicked() {
            m.chat_tab.set(i as u8);
        }
    }
    if let Some((r, name)) = open_tab {
        super::tabs::paint(
            ui.painter(),
            m,
            r,
            name,
            &font,
            super::tabs::State { open: true, ..Default::default() },
            alpha,
        );
    }
    let g = Rect::from_min_size(pos2(row.max.x - row.height(), row.min.y), Vec2::splat(row.height()));
    let resp = ui.interact(g, ui.scope_id().with("chat settings"), Sense::click());
    if let Some(s) = m.art.sprite("icons/settings") {
        let open = m.chat_settings.get();
        let c = if resp.hovered() || open { Color32::WHITE } else { Color32::from_gray(205) };
        ui.painter().add(paint::image(&s, g.min, g.width(), c.gamma_multiply(alpha)));
    }
    m.tip(ui, g, "Chat settings", "The font size, battle lines in All, their condensing, and which tabs show.");
    (g, resp.clicked())
}

/// The settings by the button (`at`, on the screen): the font size, - and +, the battle lines on All, their condensing,
/// the tabs shown (All always). Closed by the button or a click elsewhere; true when one changed.
fn settings(
    ctx: &egui::Context,
    m: &Modern,
    at: Rect,
    size: &mut f32,
    battle_in_all: &mut bool,
    condense: &mut bool,
    hidden: &mut Vec<String>,
) -> bool {
    let mut changed = false;
    // Below the button, or above it when the chat window sits in the screen's lower half.
    let up = at.center().y > ctx.content_rect().center().y;
    let (pivot, y) =
        if up { (egui::Align2::RIGHT_BOTTOM, at.min.y - 6.0) } else { (egui::Align2::RIGHT_TOP, at.max.y + 6.0) };
    super::chat_popup(m, Id::unique("modern chat settings"), "chat settings");
    let shown = egui::Area::new(Id::unique("modern chat settings"))
        .order(Order::Foreground)
        .pivot(pivot)
        .fixed_pos(pos2(at.max.x, y))
        .show(ctx, |ui| {
            let bg = ui.painter().add(egui::Shape::Noop);
            let inner = egui::Frame::NONE.inner_margin(super::MARGIN).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (r, _) = ui.allocate_exact_size(vec2(96.0, 28.0), Sense::hover());
                    ui.painter().text(
                        pos2(r.min.x, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Font Size",
                        FontId::proportional(m.theme.ui),
                        m.theme.color("text"),
                    );
                    let now = *size;
                    let mut step = |ui: &mut Ui, label: &str, d: f32| {
                        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                        let can = FONT_SIZES.contains(&(now + d));
                        let face = if !can {
                            "controls/button_disabled"
                        } else if resp.hovered() {
                            "controls/button_hover"
                        } else {
                            "controls/button_normal"
                        };
                        super::chrome::nine(ui.painter(), m, face, r, super::chrome::Scale::Fixed(0.5), Color32::WHITE);
                        let c = if can { m.theme.color("text") } else { m.theme.color("muted") };
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            label,
                            FontId::proportional(m.theme.title),
                            c,
                        );
                        if can && resp.clicked() {
                            *size += d;
                            changed = true;
                        }
                    };
                    step(ui, "\u{2212}", -1.0);
                    let (r, _) = ui.allocate_exact_size(vec2(30.0, 28.0), Sense::hover());
                    ui.painter().text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{}", now as u32),
                        FontId::proportional(m.theme.ui),
                        m.theme.color("gold"),
                    );
                    step(ui, "+", 1.0);
                });
                ui.add_space(6.0);
                // The battle lines on All, or on the Battle tab alone (not retail).
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (r, _) = ui.allocate_exact_size(vec2(96.0, 28.0), Sense::hover());
                    ui.painter().text(
                        pos2(r.min.x, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Battle in All",
                        FontId::proportional(m.theme.ui),
                        m.theme.color("text"),
                    );
                    for (val, label) in [(true, "Shown"), (false, "Hidden")] {
                        if super::craft::button(ui, m, label, 80.0, *battle_in_all == val, false)
                            && *battle_in_all != val
                        {
                            *battle_in_all = val;
                            changed = true;
                        }
                    }
                });
                ui.add_space(6.0);
                // An action's lines that differ only in their number as one line (BattleMod's condensing; not retail).
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (r, _) = ui.allocate_exact_size(vec2(96.0, 28.0), Sense::hover());
                    ui.painter().text(
                        pos2(r.min.x, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Condense",
                        FontId::proportional(m.theme.ui),
                        m.theme.color("text"),
                    );
                    for (val, label) in [(true, "On"), (false, "Off")] {
                        if super::craft::button(ui, m, label, 80.0, *condense == val, false) && *condense != val {
                            *condense = val;
                            changed = true;
                        }
                    }
                });
                ui.add_space(6.0);
                // The tabs (not retail): each lit while it shows; a hidden tab's lines still show on All.
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (r, _) = ui.allocate_exact_size(vec2(96.0, 28.0), Sense::hover());
                    ui.painter().text(
                        pos2(r.min.x, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Tabs",
                        FontId::proportional(m.theme.ui),
                        m.theme.color("text"),
                    );
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for row in (1..TABS.len()).collect::<Vec<_>>().chunks(3) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                for &i in row {
                                    let shown = tab_shown(hidden, i);
                                    if super::craft::button(ui, m, TABS[i].0, 104.0, shown, false) {
                                        if shown {
                                            hidden.push(TABS[i].0.to_string());
                                        } else {
                                            hidden.retain(|h| h != TABS[i].0);
                                        }
                                        changed = true;
                                    }
                                }
                            });
                        }
                    });
                });
            });
            let r = inner.response.rect;
            ui.painter().set(bg, super::borders::window(m, "window_normal", r));
            r
        });
    let r = shown.inner;
    let away = ctx.input(|i| {
        i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p) && !at.contains(p))
    });
    if away {
        m.chat_settings.set(false);
    }
    changed
}

/// What the chat window shows: the lines (timestamp, text, colour, chat line or not), the chat line while typing,
/// and whether a message waits for a key.
pub struct ChatView<'a> {
    /// The lines: timestamp, text, colour, chat mode (combat::NO_MODE without one), whether it names us, its index in
    /// the log.
    pub lines: Vec<(String, &'a str, [u8; 4], u16, bool, usize)>,
    pub input: Option<InputView>,
    pub waiting: bool,
    /// The lines of the message's open page while it waits (their indices in the log): what the key is for.
    pub held: Vec<usize>,
    /// The lines each tab has had since it was last shown (rChat's unread markers).
    pub unread: [u32; 11],
}

/// Other players' lines (retail's incoming modes: say, shout, yell, tell, party, linkshells, emote, unity, assist).
fn incoming(mode: u16) -> bool {
    matches!(mode, 9 | 10 | 0xb | 0xc | 0xd | 0xe | 0xf | 0xd4 | 0xd6 | 0xdc | 0xde)
}

/// Whether `line` names `me` as a word (rChat's mentions; any case).
pub fn mentions(line: &str, me: &str) -> bool {
    if me.is_empty() {
        return false;
    }
    let (l, n) = (line.to_lowercase(), me.to_lowercase());
    let word = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    l.match_indices(&n).any(|(at, _)| word(l[..at].chars().next_back()) && word(l[at + n.len()..].chars().next()))
}

/// The unread counts for the tabs (not All, not Battle): what each tab shows since it (or All showing it) was last
/// on screen; the shown tab's mark moves to the log's end.
fn unread(m: &Modern, w: &World, battle_in_all: bool) -> [u32; 11] {
    let (n, base) = (w.chat.len(), w.chat.start());
    let modes = w.chat.modes();
    let mut seen = m.chat_seen.borrow_mut();
    let tab = m.chat_tab.get() as usize;
    for t in 0..TABS.len() {
        let looked = t == tab || (tab == 0 && (t != BATTLE_TAB as usize || battle_in_all));
        if seen[t].is_none() || looked {
            seen[t] = Some(n);
        }
    }
    let mut out = [0u32; 11];
    for (t, o) in out.iter_mut().enumerate().skip(1).take(TABS.len() - 2) {
        let from = seen[t].unwrap_or(n).clamp(base, n);
        *o = modes[from - base..].iter().filter(|&&md| shows(t as u8, md, battle_in_all)).count() as u32;
    }
    out
}

/// The chat line: its channel, its pieces (phrases flagged) and the caret's character index.
pub struct InputView {
    pub channel: &'static str,
    pub pieces: Vec<(String, bool)>,
    pub caret: usize,
    /// The selection (Shift + arrows or the mouse): its first and last char.
    pub sel: Option<(usize, usize)>,
    /// The auto-translate list (Tab): the candidates and the cursor.
    pub fep: Option<(Vec<String>, usize)>,
    /// An IME's text being composed at the caret.
    pub preedit: String,
    /// Ours: the mods' commands the line's first word names, or one command's forms (cmdhint.rs).
    pub cmds: Option<super::super::cmdhint::Hint>,
}

/// The channel a line goes to (chatctrl::line_mode's codes).
fn channel(mode: u8) -> &'static str {
    match mode {
        2 => "Say",
        3 => "Shout",
        4 => "Tell",
        5 => "Party",
        6 => "Linkshell",
        0xc => "Linkshell 2",
        0xb => "Unity",
        0xe | 0xf => "Assist",
        _ => "Command",
    }
}

/// A line's timestamp as the log has it (config 0xb5 on chat lines, the extra's every-line switch).
fn stamp_of(stamps: (u32, bool), time: [u8; 3], chat: bool) -> String {
    match stamps {
        (mode, _) if chat && mode != 0 => cfgapply::stamp_text(mode, time),
        (mode, true) => cfgapply::stamp_text(if mode == 0 { 2 } else { mode }, time),
        _ => String::new(),
    }
}

pub fn view(w: &World) -> ChatView<'_> {
    view_keep(w, KEEP)
}

/// The view with the newest `keep` lines.
fn view_keep(w: &World, keep: usize) -> ChatView<'_> {
    let end = w.chat.len();
    view_of(w, end.saturating_sub(keep).max(w.chat.start())..end)
}

/// The view of lines `ks` (their numbers, in log order): their stamps and mentions worked out for these alone.
fn view_of(w: &World, ks: impl IntoIterator<Item = usize>) -> ChatView<'_> {
    let stamps = (w.game.get(0xb5), w.stamp_all_lines);
    let lines = ks
        .into_iter()
        .filter_map(|k| {
            let ((line, c), (time, chat, _)) = w.chat.timed(k)?;
            let mode = w.chat.mode(k)?;
            Some((stamp_of(stamps, time, chat), line.as_str(), *c, mode, incoming(mode) && mentions(line, &w.name), k))
        })
        .collect::<Vec<(String, &str, [u8; 4], u16, bool, usize)>>();
    let waiting = event::prompt(w);
    // The open page's rows are the lines carrying the log's mark 1 (ChatLog `marks`; retail's record +0x12, which it
    // sets to 1 on lines printed in the event message modes 0x98 / 0xbe).
    let held = if waiting { lines.iter().map(|l| l.5).filter(|&k| w.chat.mark(k) == 1).collect() } else { Vec::new() };
    let input = w.typing.then(|| InputView {
        channel: channel(super::super::chatctrl::line_mode(&w.chat_input, w.chat_mode)),
        pieces: fep::pieces(w, &w.chat_input),
        caret: fep::caret(w),
        sel: fep::selection(w),
        fep: w.fep.as_ref().map(|f| (f.cands.iter().map(|c| c.text.clone()).collect(), f.sel)),
        preedit: w.ime_preedit.clone(),
        cmds: super::super::cmdhint::hint(w),
    });
    ChatView { lines, input, waiting, held, unread: [0; 11] }
}

/// The chat line in the pack's focused input at `r`: the channel, the text (phrases in their blue) at `size` and the
/// caret.
fn input(ui: &mut Ui, m: &Modern, v: &InputView, t: f32, size: f32, r: Rect) {
    super::chrome::nine(
        ui.painter(),
        m,
        "controls/input_focused",
        r,
        super::chrome::Scale::Fit(r.height()),
        Color32::WHITE,
    );
    let font = FontId::proportional(size);
    // The channel as a tab on the line's top edge (it takes no click); the line keeps what was typed.
    let tf = FontId::proportional(m.theme.small);
    let tw = ui.fonts_mut(|f| f.layout_no_wrap(v.channel.to_string(), tf.clone(), Color32::WHITE).size().x);
    let tab = Rect::from_min_size(pos2(r.min.x + 10.0, r.min.y - TAB_RISE), vec2(tw + 28.0, TAB_H));
    super::chrome::nine(ui.painter(), m, "controls/tab_active", tab, super::chrome::Scale::Stretch, Color32::WHITE);
    ui.painter().text(tab.center() + vec2(0.0, 1.0), egui::Align2::CENTER_CENTER, v.channel, tf, m.theme.color("gold"));
    let p = ui.painter().with_clip_rect(r.shrink(4.0));
    let mut x = r.min.x + 12.0;
    // The mouse: a press puts the caret, a drag selects, a right click opens the menu (chatsel.rs).
    let stops = chatsel::line_stops(ui, &v.pieces, &font, x);
    let resp = ui.interact(r, Id::unique("modern chat line"), Sense::click_and_drag());
    chatsel::line_mouse(m, &resp, &stops);
    m.line_sel.set(v.sel.is_some());
    if let Some((a, b)) = v.sel {
        let at = |c: usize| stops.iter().find(|s| s.0 >= c).map_or(x, |s| s.1);
        p.rect_filled(
            Rect::from_min_max(pos2(at(a), r.center().y - size * 0.62), pos2(at(b), r.center().y + size * 0.62)),
            2.0,
            m.theme.color("focus").gamma_multiply(0.45),
        );
    }
    let (mut caret_x, mut chars) = (x, 0);
    for (text, phrase) in &v.pieces {
        let c = if *phrase { m.theme.color("phrase") } else { m.theme.color("text") };
        // A phrase is one unit of four chars in the line (fep.rs): the caret stands before or after it.
        let n = if *phrase { 4 } else { text.chars().count() };
        if v.caret >= chars && v.caret <= chars + n {
            let before: String = if *phrase {
                if v.caret > chars { text.clone() } else { String::new() }
            } else {
                text.chars().take(v.caret - chars).collect()
            };
            caret_x = x + ui.fonts_mut(|f| f.layout_no_wrap(before, font.clone(), c).size().x);
        }
        x = p.text(pos2(x, r.center().y), egui::Align2::LEFT_CENTER, text, font.clone(), c).max.x;
        chars += n;
    }
    if v.caret >= chars {
        caret_x = x;
    }
    let (top, bottom) = (r.center().y - size * 0.55, r.center().y + size * 0.55);
    m.ime_caret.set(Some(Rect::from_min_max(pos2(caret_x, top), pos2(caret_x + 2.0, bottom))));
    // An IME's composition at the caret, underlined, over what follows it.
    if !v.preedit.is_empty() {
        let g = ui.fonts_mut(|f| f.layout_no_wrap(v.preedit.clone(), font.clone(), m.theme.color("text")));
        let box_r = Rect::from_min_size(pos2(caret_x, top - 2.0), vec2(g.size().x + 2.0, bottom - top + 4.0));
        p.rect_filled(box_r, 2.0, m.theme.color("charcoal"));
        p.text(
            pos2(caret_x + 1.0, r.center().y),
            egui::Align2::LEFT_CENTER,
            &v.preedit,
            font.clone(),
            m.theme.color("text"),
        );
        p.hline(
            (caret_x + 1.0)..=(caret_x + 1.0 + g.size().x),
            bottom + 1.0,
            egui::Stroke::new(1.0, m.theme.color("text")),
        );
    } else if (10..=24).contains(&((t * 30.0) as u64 % 26)) {
        p.vline(
            caret_x + 1.0,
            (r.center().y - size * 0.55)..=(r.center().y + size * 0.55),
            egui::Stroke::new(1.5, m.theme.color("text")),
        );
    }
    if let Some((cands, sel)) = &v.fep {
        candidates(ui, m, cands, *sel, pos2(caret_x - 8.0, r.min.y - TAB_H));
    } else if let Some(h) = &v.cmds {
        commands(ui, m, h, pos2(r.min.x, r.min.y - TAB_H));
    }
}

/// Ours: the mods' command forms over the chat line (cmdhint.rs), as the auto-translate list's panel: each form as it
/// would be typed (the pick lit), its mod and help muted beside it; "n of m" under a full page.
fn commands(ui: &mut Ui, m: &Modern, h: &super::super::cmdhint::Hint, bottom_left: egui::Pos2) {
    use super::super::cmdhint::{note, page};
    let font = FontId::proportional(m.theme.small);
    let (first, rows) = page(h);
    let notes: Vec<String> = rows.iter().map(|r| note(r, " \u{b7} ")).collect();
    let width = |ui: &Ui, s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    super::chat_popup(m, Id::unique("command hint"), "command hint");
    egui::Area::new(Id::unique("command hint"))
        .order(Order::Foreground)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(bottom_left)
        .show(ui.ctx(), |ui| {
            let left = rows.iter().map(|r| width(ui, &r.text)).fold(0.0, f32::max);
            let right = notes.iter().map(|n| width(ui, n)).fold(0.0, f32::max);
            let total = (left + 18.0 + right + 12.0).clamp(200.0, 760.0);
            // Opaque: it sits over the chat log's lines.
            egui::Frame::NONE
                .fill(m.theme.color("charcoal"))
                .stroke(egui::Stroke::new(1.0, m.theme.color("bronze")))
                .corner_radius(6.0)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    for (k, (r, n)) in rows.iter().zip(&notes).enumerate() {
                        let (rr, _) = ui.allocate_exact_size(vec2(total, m.theme.small + 8.0), Sense::hover());
                        let lit = h.sel == Some(first + k);
                        if lit {
                            ui.painter().rect_filled(rr, 4.0, m.theme.color("focus").gamma_multiply(0.35));
                        }
                        let p = ui.painter().with_clip_rect(rr);
                        let c = if lit { m.theme.color("gold") } else { m.theme.color("text") };
                        p.text(
                            pos2(rr.min.x + 6.0, rr.center().y),
                            egui::Align2::LEFT_CENTER,
                            &r.text,
                            font.clone(),
                            c,
                        );
                        let hx = rr.min.x + 6.0 + left + 18.0;
                        let n = super::kit::elide(ui, n, &font, rr.max.x - 6.0 - hx);
                        p.text(
                            pos2(hx, rr.center().y),
                            egui::Align2::LEFT_CENTER,
                            n,
                            font.clone(),
                            m.theme.color("muted"),
                        );
                    }
                    if h.rows.len() > rows.len() {
                        ui.label(
                            egui::RichText::new(format!("{} of {} (Up / Down)", first + rows.len(), h.rows.len()))
                                .size(m.theme.small - 1.0)
                                .color(m.theme.color("muted")),
                        );
                    }
                });
        });
}

/// The auto-translate list over the chat line at the word (retail's "menu    fep"): "n/m", a page of seven, the
/// cursor's row lit; its keys stay fep.rs's (Tab / arrows move, Enter takes, Escape closes).
pub(super) fn candidates(ui: &mut Ui, m: &Modern, cands: &[String], sel: usize, bottom_left: egui::Pos2) {
    let font = FontId::proportional(m.theme.small);
    let first = sel / fep::ROWS * fep::ROWS;
    super::chat_popup(m, Id::unique("fep list"), "fep list");
    egui::Area::new(egui::Id::unique("fep list"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(bottom_left)
        .show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(m.bg(m.theme.color("charcoal")))
                .stroke(egui::Stroke::new(1.0, m.theme.color("bronze")))
                .corner_radius(6.0)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    ui.set_min_width(160.0);
                    ui.label(
                        egui::RichText::new(format!("{}/{}", sel + 1, cands.len()))
                            .size(m.theme.small - 1.0)
                            .color(m.theme.color("muted")),
                    );
                    for (k, c) in cands.iter().enumerate().skip(first).take(fep::ROWS) {
                        let (rr, _) = ui.allocate_exact_size(
                            vec2(ui.available_width().max(160.0), m.theme.small + 8.0),
                            Sense::hover(),
                        );
                        if k == sel {
                            ui.painter().rect_filled(rr, 4.0, m.theme.color("focus").gamma_multiply(0.35));
                        }
                        ui.painter().text(
                            pos2(rr.min.x + 6.0, rr.center().y),
                            egui::Align2::LEFT_CENTER,
                            c,
                            font.clone(),
                            if k == sel { m.theme.color("gold") } else { m.theme.color("text") },
                        );
                    }
                });
        });
}

/// Whether the waiting page is pinned: of the lines shown (`shown`, newest first) it is there, and a line newer than
/// it has come in under it. While it is the newest itself nothing is pinned.
fn pinned(shown: impl IntoIterator<Item = usize>, held: &[usize]) -> bool {
    let mut shown = shown.into_iter();
    shown.next().is_some_and(|k| !held.contains(&k)) && shown.any(|k| held.contains(&k))
}

/// What the rule gives the window this frame (logwin::LogAnim): its height in rows over its chrome (eased; below 0 the
/// chrome itself folding away), the rows to draw from the displayed one up, the rows newer than it, and the slide in
/// 16ths of a row (retail's typing row left out: the chat line takes its row).
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub rows: f32,
    /// The most rows it grows to (its room).
    pub full: f32,
    pub draw_n: usize,
    pub pending: usize,
    pub slide: i32,
}

/// The window's height without lines: its margins, the tab row and the gap under it.
fn chrome() -> f32 {
    super::ROOM_MARGIN.sum().y + TAB_H + GAP
}

/// The lines' wrap width for a room: its inside, less a little air at the right.
fn wrap_width(room: Vec2) -> f32 {
    room.x - super::ROOM_MARGIN.sum().x - 6.0
}

/// The chat window under the retail log's rule: each wrapped row a new line brings keeps it open a period longer, up to
/// the lines its room holds (retail's max lines; moving or resizing a panel shows them all), a row goes every period down to the min
/// lines, Escape takes one, the chat line opens two, the height eases toward the lines as retail's (half a row a frame
/// while more than a row away, then a sixth), new rows slide in, and with none it goes on folding down through its
/// chrome until it is gone, carrying what rides on it. The full log closes it, as retail closes the small logs.
pub fn panel(p: &mut Panels, w: &mut World) {
    // A message waiting for a key (an NPC talking) shows on All: the channel tabs never show it (retail's either). A
    // tab the settings hid goes back to All too.
    if (super::super::event::prompt(w) || !tab_shown(p.chat_hidden, p.m.chat_tab.get() as usize))
        && p.m.chat_tab.get() != 0
    {
        p.m.chat_tab.set(0);
    }
    if w.full_log.is_some() {
        full(p, w);
        return;
    }
    let m = p.m;
    let tab = m.chat_tab.get();
    let battle_in_all = *p.battle_in_all;
    let font = FontId::proportional(*p.chat_font);
    let room = p.room("chat", default_room(p.ctx));
    let wrap = wrap_width(room);
    let row = p.ctx.fonts_mut(|f| f.row_height(&font));
    let mut rule = w.log_rule;
    rule.cfg.max = (room.y / row).floor().clamp(1.0, 24.0);
    rule.cfg.min = rule.cfg.min.min(rule.cfg.max);
    rule.focused |= m.arranging.replace(false);
    // The settings popup holds the window as it is (it went with the window when that folded away), and so do the
    // pointer over it and its right-click menu (lines being selected must not fold away).
    let over = p.ctx.pointer_hover_pos().is_some_and(|q| m.rects.borrow().get("chat").is_some_and(|r| r.contains(q)));
    rule.stacked |= m.chat_settings.get() || over || m.chat_menu.borrow().is_some();
    let stamps = (w.game.get(0xb5), w.stamp_all_lines);
    let ml = &mut w.modern_log;
    if std::mem::take(&mut ml.fill) {
        ml.anim.fill(&rule.cfg);
    }
    ml.anim.chat_line(rule.typing, &rule.cfg);
    let key = (wrap.to_bits(), font.size.to_bits(), tab);
    if ml.key != key {
        // A rewrap (FUN_10162d60): the newest shown, nothing sliding, nothing counted.
        (ml.key, ml.seen, ml.folds) = (key, w.chat.len(), w.chat.folds().0);
        ml.anim.settle();
    }
    let modes = w.chat.modes();
    let base = w.chat.start();
    for (((line, c), (time, chat, _)), mode) in
        w.chat.iter_timed().zip(modes.iter().copied()).skip(ml.seen.saturating_sub(base))
    {
        if shows(tab, mode, battle_in_all) {
            let job = line_job((&stamp_of(stamps, time, chat), Color32::WHITE), line, *c, &font, wrap);
            for _ in 0..p.ctx.fonts_mut(|f| f.layout_job(job)).rows.len().max(1) {
                ml.anim.add_line(&rule.cfg);
            }
        }
    }
    ml.seen = w.chat.len();
    // A repeat folded into the last line ("(x13)") keeps the window open as a new line would, without a new row.
    let (folds, last) = w.chat.folds();
    if folds != ml.folds {
        let shown = last.and_then(|k| w.chat.mode(k)).is_some_and(|mode| shows(tab, mode, battle_in_all));
        if shown {
            for _ in 0..(folds - ml.folds).min(rule.cfg.max as u64) {
                ml.anim.extend(&rule.cfg);
            }
        }
        ml.folds = folds;
    }
    let frames = ml.ticker.frames();
    ml.anim.run(&rule, frames);
    let floor = -chrome() / row;
    let target = if ml.anim.lines() > 0 { ml.anim.lines() as f32 } else { floor };
    let mut h = ml.shown.unwrap_or(floor);
    for _ in 0..frames {
        let d = target - h;
        let step = if d.abs() > 1.0 { 0.5 } else { 1.0 / 6.0 };
        h = if d.abs() <= step { target } else { h + step * d.signum() };
    }
    ml.shown = Some(h.max(floor));
    let a = &ml.anim;
    let shown = Shown {
        rows: h.max(floor),
        full: rule.cfg.max,
        draw_n: a.draw_n(),
        pending: a.pending(),
        slide: a.off() + if rule.line_open { 16 } else { 0 },
    };
    let mut v = view(w);
    v.unread = unread(m, w, *p.battle_in_all);
    draw(p, &v, shown, rule.line_open);
    chatsel::apply(m, w);
}

/// A line's text as drawn (its timestamp, the game's glyphs as text, the auto-translate braces): what a selection
/// counts chars in and copies.
fn line_text(stamp: &str, line: &str) -> String {
    line_job((stamp, Color32::WHITE), line, [0x80; 4], &FontId::default(), f32::INFINITY).text
}

/// The full log's find: the lines of tab `tab` holding `find` (any case), worked out again only when the log, the
/// text or the tab change (every line every frame before).
fn found_lines(m: &Modern, w: &World, find: &str, tab: u8, battle_in_all: bool) -> std::rc::Rc<Vec<usize>> {
    let key = (w.chat.start(), w.chat.len(), w.chat.edits(), find.to_string(), tab, battle_in_all);
    if let Some((k, f)) = m.log_found.borrow().as_ref()
        && *k == key
    {
        return f.clone();
    }
    let f = find.to_lowercase();
    let lines: Vec<usize> = (w.chat.start()..w.chat.len())
        .filter(|&k| {
            w.chat.mode(k).is_some_and(|md| shows(tab, md, battle_in_all))
                && w.chat
                    .timed(k)
                    .is_some_and(|((l, _), _)| crate::dat::font::strip_codes(l).to_lowercase().contains(&f))
        })
        .collect();
    let lines = std::rc::Rc::new(lines);
    *m.log_found.borrow_mut() = Some((key, lines.clone()));
    lines
}

/// The selected text of the lines shown on tab `tab`, for Ctrl+C and the menu.
fn selected(m: &Modern, v: &ChatView, tab: u8, battle_in_all: bool) {
    let sel = m.log_sel.borrow().filter(|s| !s.empty());
    let text = sel.map(|s| {
        let lines: Vec<(usize, String)> = v
            .lines
            .iter()
            .filter(|l| shows(tab, l.3, battle_in_all) && s.span(l.5, usize::MAX).is_some())
            .map(|l| (l.5, line_text(&l.0, l.1)))
            .collect();
        s.text(&lines)
    });
    *m.log_text.borrow_mut() = text;
}

/// A line naming us (rChat's mentions): a faint gold wash behind it and a gold bar at its left.
fn mention_mark(p: &egui::Painter, m: &Modern, r: Rect) {
    p.rect_filled(
        Rect::from_min_max(pos2(r.min.x - 4.0, r.min.y), pos2(r.max.x + 6.0, r.max.y)),
        3.0,
        m.theme.color("gold").gamma_multiply(0.24),
    );
    p.rect_filled(
        Rect::from_min_max(pos2(r.min.x - 8.0, r.min.y + 1.0), pos2(r.min.x - 5.5, r.max.y - 1.0)),
        1.0,
        m.theme.color("gold"),
    );
}

/// A channel tab with nothing on it says so (and where everything is).
fn empty_tab(p: &egui::Painter, m: &Modern, tab: u8, at: egui::Pos2, size: f32) {
    let name = TABS.get(tab as usize).map_or("", |t| t.0);
    p.text(
        at,
        egui::Align2::LEFT_TOP,
        format!("No {name} messages. All shows everything."),
        FontId::proportional(size * 0.85),
        m.theme.color("muted"),
    );
}

/// The full log (Enter on the focused log) in the chat window itself: from under the top bar to its bottom, its tabs,
/// the lines from `scroll` rows above the newest; the wheel and the full log's keys scroll it.
fn full(p: &mut Panels, w: &mut World) {
    let Some(fl) = w.full_log else { return };
    let m = p.m;
    // Num+ (the full log's tab key): the next tab in the row.
    if std::mem::take(&mut w.full_log_next) {
        let next = (1..=TABS.len())
            .map(|d| (m.chat_tab.get() as usize + d) % TABS.len())
            .find(|&i| tab_shown(p.chat_hidden, i))
            .unwrap_or(0);
        m.chat_tab.set(next as u8);
    }
    let size = *p.chat_font;
    let font = FontId::proportional(size);
    let row = p.ctx.fonts_mut(|f| f.row_height(&font));
    let sh = p.ctx.content_rect().height();
    let place = p.place("chat");
    // Retail's full log starts at 48 of the 448 layout; what rides on the chat window (the location panel ...) keeps
    // its room above it (last frame's stack).
    let bottom = if place.anchor.is_none() && place.b > 0.0 { place.b * sh } else { sh * 0.985 };
    let riders = {
        let rects = m.rects.borrow();
        rects.get("chat").map_or(0.0, |c| {
            rects
                .iter()
                .filter(|(id, _)| id.as_str() != "chat" && p.rests_on(id, "chat"))
                .map(|(_, r)| c.min.y - r.min.y)
                .fold(0.0, f32::max)
        })
    };
    let height = (bottom - sh * 0.107 - riders).max(chrome() + 4.0 * row);
    let lines_h = height - chrome();
    let tab = m.chat_tab.get();
    let battle_in_all = *p.battle_in_all;
    // The find (client/mod.rs log_find_events): the tab's lines holding the text, any case.
    let find = w.log_find.clone();
    let found = find.as_deref().map(|f| found_lines(m, w, f, tab, battle_in_all));
    // Only the lines that can show (each at least a row): the rows scrolled past, a screenful, and the selection's.
    let need = fl.scroll + (lines_h / row).ceil() as usize + 2;
    let shows_k = |k: usize| w.chat.mode(k).is_some_and(|md| shows(tab, md, battle_in_all));
    let mut ks: Vec<usize> = match &found {
        Some(f) => f.iter().rev().take(need).copied().collect(),
        None => (w.chat.start()..w.chat.len()).rev().filter(|&k| shows_k(k)).take(need).collect(),
    };
    if let Some(s) = m.log_sel.borrow().filter(|s| !s.empty()) {
        let oldest = ks.last().copied().unwrap_or(w.chat.len());
        let lo = s.anchor.0.min(s.head.0).max(w.chat.start());
        match &found {
            Some(f) => ks.extend(f.iter().copied().filter(|&k| k >= lo && k < oldest)),
            None => ks.extend((lo..oldest).filter(|&k| shows_k(k))),
        }
    }
    ks.sort_unstable();
    let mut v = view_of(w, ks);
    v.unread = unread(m, w, battle_in_all);
    let t = p.ctx.input(|i| i.time) as f32;
    let mut button = (Rect::NOTHING, false);
    let (mut short, mut hovered) = (None, false);
    let (mut clicked, mut picked) = (None, None);
    // The hidden tabs out of `p` for the frame (the window's closure can't borrow it), back after.
    let hidden = std::mem::take(p.chat_hidden);
    let r = p.show(
        "chat",
        Show { size: default_room(p.ctx), resizable: true, height: Some(height), ..Default::default() },
        |ui, room| {
            ui.spacing_mut().item_spacing.y = 0.0;
            button = tabs(ui, m, 1.0, &v.unread, &hidden);
            ui.add_space(GAP);
            let (area, resp) = ui.allocate_exact_size(vec2(ui.available_width(), lines_h), Sense::click_and_drag());
            hovered = resp.hovered();
            let selecting = m.log_sel.borrow().is_some_and(|s| !s.empty());
            clicked = (resp.clicked() && !selecting).then(|| resp.interact_pointer_pos()).flatten();
            let wrap = wrap_width(room);
            // The chat line in the bottom row while typing.
            let input_r = v.input.as_ref().map(|_| {
                Rect::from_min_max(pos2(area.min.x, area.max.y - row - 5.0), pos2(area.max.x, area.max.y + 5.0))
            });
            // The find's field at the top of the lines.
            let area = match &find {
                Some(f) => {
                    let fr = Rect::from_min_size(area.min, vec2(area.width().min(420.0), 26.0));
                    super::chrome::nine(
                        ui.painter(),
                        m,
                        "controls/input_focused",
                        fr,
                        super::chrome::Scale::Fit(fr.height()),
                        Color32::WHITE,
                    );
                    if let Some(s) = m.art.sprite("controls/search") {
                        ui.painter().add(paint::image(
                            &s,
                            pos2(fr.min.x + 6.0, fr.center().y - 8.0),
                            16.0,
                            Color32::WHITE,
                        ));
                    }
                    let shown = found.as_ref().map_or(0, |f| f.len());
                    let blink = if (t * 2.0) as i64 % 2 == 0 { "|" } else { "" };
                    ui.painter().text(
                        pos2(fr.min.x + 28.0, fr.center().y),
                        egui::Align2::LEFT_CENTER,
                        format!("{f}{blink}"),
                        FontId::proportional(m.theme.small),
                        m.theme.color("text"),
                    );
                    ui.painter().text(
                        pos2(fr.max.x + 10.0, fr.center().y),
                        egui::Align2::LEFT_CENTER,
                        format!("{shown} lines"),
                        FontId::proportional(m.theme.small),
                        m.theme.color("muted"),
                    );
                    Rect::from_min_max(pos2(area.min.x, fr.max.y + 6.0), area.max)
                }
                None => area,
            };
            let lines = Rect::from_min_max(area.min, pos2(area.max.x, input_r.map_or(area.max.y, |r| r.min.y - TAB_H)));
            let painter = ui.painter().with_clip_rect(
                Rect::from_min_max(
                    lines.min - vec2(10.0, 0.0),
                    lines.max + vec2(0.0, if input_r.is_some() { 0.0 } else { 4.0 }),
                )
                .intersect(ui.clip_rect()),
            );
            let mut y = lines.max.y + fl.scroll as f32 * row;
            let open = w.charlnk.as_ref().map(|c| c.line);
            let sel = *m.log_sel.borrow();
            let mut drawn: chatsel::Drawn = Vec::new();
            for (st, line, c, mode, named, k) in v.lines.iter().rev() {
                if !shows(tab, *mode, battle_in_all) {
                    continue;
                }
                if y <= area.min.y {
                    break;
                }
                let galley = painter.layout_job(line_job((st, m.theme.color("muted")), line, *c, &font, wrap));
                y -= galley.size().y;
                let lr = Rect::from_min_size(pos2(area.min.x, y), vec2(area.width(), galley.size().y));
                // A player's line (charlnk's) lights under the pointer and while its menu is open.
                let player = w.chat.who(*k).is_some();
                if player && (open == Some(*k) || hovered && ui.rect_contains_pointer(lr.intersect(lines))) {
                    painter.rect_filled(lr.expand2(vec2(4.0, 0.0)), 3.0, m.theme.color("gold").gamma_multiply(0.14));
                }
                if clicked.is_some_and(|p| lr.intersect(lines).contains(p)) {
                    picked = Some((*k, crate::dat::font::strip_codes(line).to_string()));
                }
                if *named {
                    mention_mark(
                        &painter,
                        m,
                        Rect::from_min_size(pos2(area.min.x, y), vec2(galley.size().x, galley.size().y)),
                    );
                }
                let at = pos2(area.min.x, y);
                if let Some(span) = sel.and_then(|s| s.span(*k, galley.text().chars().count())) {
                    chatsel::wash(&painter, m, &galley, at, span);
                }
                drawn.push((*k, at, galley.clone()));
                painter.galley(at, galley.clone(), m.theme.color("text"));
                icons(&painter, m, line, &galley, at);
            }
            chatsel::log_mouse(m, &resp, &drawn);
            // The oldest line reached below the top: scrolled past it by this many rows.
            if tab != 0 && y >= lines.max.y + fl.scroll as f32 * row - 0.5 {
                empty_tab(&painter, m, tab, pos2(area.min.x, lines.max.y - row), size);
            }
            if y > area.min.y + 0.5 {
                short = Some(((y - area.min.y) / row).floor() as usize);
            }
            if let (Some(i), Some(r)) = (&v.input, input_r) {
                input(ui, m, i, t, size, r);
            }
        },
    );
    selected(m, &v, tab, battle_in_all);
    chatsel::draw_menu(p.ctx, m);
    if let Some(r) = r {
        m.chat_edge.set(Some((r, false)));
    }
    // The full log covers the edge windows (the Timers) while it is open.
    if r.is_some() {
        p.ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, egui::Id::unique(("modern panel", "chat"))));
    }
    // A click on a line is the full log's Enter there (charlnk.rs); the menu opens beside the window at its height.
    if let Some((k, text)) = picked
        && w.confirm.is_none()
    {
        let at = r.map_or(pos2(0.0, 0.0), |r| {
            pos2(r.max.x + 8.0, p.ctx.pointer_latest_pos().map_or(r.min.y, |q| q.y - 20.0))
        });
        m.charlnk_at.set(Some(at));
        super::super::charlnk::open(w, Some((k, text)));
    }
    if let Some(f) = w.full_log.as_mut() {
        if let Some(k) = short {
            f.scroll = f.scroll.saturating_sub(k);
        }
        if hovered {
            let d = p.ctx.input(|i| i.smooth_scroll_delta.y) / row + m.wheel.get();
            let rows = d.trunc();
            m.wheel.set(d - rows);
            f.scroll = (f.scroll as f32 + rows).max(0.0) as usize;
        }
    }
    if button.1 {
        m.chat_settings.set(!m.chat_settings.get());
    }
    *p.chat_hidden = hidden;
    if r.is_some()
        && m.chat_settings.get()
        && settings(p.ctx, m, button.0, p.chat_font, p.battle_in_all, p.condense, p.chat_hidden)
    {
        *p.changed = true;
    }
    chatsel::apply(m, w);
}

/// How far the pinned page's frame reaches around its text (to the right; above and below what is drawn of it, see
/// `ink`), how far to the left (more: a line naming us has its mention bar there), how far the mention wash reaches
/// above and below the text, and the gap between the frame and the lines above.
const PIN_PAD: Vec2 = vec2(6.0, 5.0);
const PIN_LEFT: f32 = 11.0;
const PIN_WASH: f32 = 2.0;
const PIN_GAP: f32 = 3.0;

/// From where to where down a laid out line its text is drawn (from the line's top): the face's own letters' reach
/// (`band`: a capital's top to a descender's bottom, whatever the line's letters), further where its glyphs go
/// further (the fallback faces' kanji stand higher in the row).
fn ink(galley: &egui::Galley, band: (f32, f32)) -> (f32, f32) {
    let (first, last) = (galley.rows.first().map_or(0.0, |r| r.pos.y), galley.rows.last().map_or(0.0, |r| r.pos.y));
    ((first + band.0).min(galley.mesh_bounds.min.y), (last + band.1).max(galley.mesh_bounds.max.y))
}

/// The frame of the pinned page at `r`: a shadow under it, an opaque body, a bronze outline and a light top edge, so
/// it reads as standing over the log.
fn pin_frame(m: &Modern, r: Rect) -> Shape {
    let round = CornerRadius::same(4);
    let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 12, spread: 1, color: Color32::from_black_alpha(210) };
    Shape::Vec(vec![
        Shape::Rect(shadow.as_shape(r, round)),
        Shape::Rect(RectShape::filled(r, round, m.theme.color("surface"))),
        Shape::Rect(RectShape::stroke(r, round, Stroke::new(1.0, m.theme.color("bronze")), StrokeKind::Inside)),
        Shape::line_segment(
            [pos2(r.min.x + 4.0, r.min.y + 1.5), pos2(r.max.x - 4.0, r.min.y + 1.5)],
            Stroke::new(1.0, Color32::from_white_alpha(26)),
        ),
    ])
}

/// Retail's kaipage arrow (a notched copper arrowhead, 10 x 11 on a 16 px row, 6 shimmer frames) in the theme's gold,
/// left at `at.x`, centred on `at.y`.
fn prompt_arrow(painter: &egui::Painter, m: &Modern, at: egui::Pos2, row: f32, t: f32) {
    let (w, h) = (row * 0.62, row * 0.68);
    let (l, r, top) = (at.x, at.x + w, at.y - h / 2.0);
    let (tl, tr, notch, tip) =
        (pos2(l, top), pos2(r, top), pos2(l + w / 2.0, top + h * 0.34), pos2(l + w / 2.0, top + h));
    let gold = m.theme.color("gold");
    // The shimmer: the lit facet swaps sides on a 1.2 s cycle.
    let lit = (t * std::f32::consts::TAU / 1.2).sin() * 0.5 + 0.5;
    let facet = |k: f32| gold.lerp_to_gamma(Color32::WHITE, 0.15 + 0.35 * k);
    painter.add(Shape::convex_polygon(vec![tl, notch, tip], facet(lit), Stroke::NONE));
    painter.add(Shape::convex_polygon(vec![notch, tr, tip], facet(1.0 - lit), Stroke::NONE));
    painter.add(Shape::closed_line(vec![tl, notch, tr, tip], Stroke::new(1.0, m.theme.color("bronze"))));
}

/// The chat window for the rule's frame `s`: the tabs, the rows from the displayed one up, the chat line in the bottom
/// row with an empty row above it as retail leaves (`lift`; the channel tab's height where a row is less), the Enter
/// arrow after the newest line while a message waits (retail's kaipage). Once other lines come in under the waiting page it stays at the bottom in a raised frame
/// with the arrow, and the newer lines run above it. The frame is the modern chat's own, not retail's rem4line:
/// that shows the page (4 rows of it at most) only once a log at its max lines has drawn down to a row that is
/// still the page's, at the log's top (MODLOG "rem4line / rem4li2 and spoolmsg / splmsg2"). Ours is at the bottom
/// from the first newer line, and only while the page waits for a key.
pub fn draw(p: &mut Panels, v: &ChatView, s: Shown, lift: bool) {
    let m = p.m;
    let tab = m.chat_tab.get();
    let battle_in_all = *p.battle_in_all;
    let t = p.ctx.input(|i| i.time) as f32;
    let size = *p.chat_font;
    let font = FontId::proportional(size);
    let row = p.ctx.fonts_mut(|f| f.row_height(&font));
    // The space between the chat line's row and the lines over it: the row the log's rule leaves while the line is
    // open (logwin.rs, LogAnim::step's typing shift). The channel tab is the modern chat's own, not retail's, and as
    // tall at any font size, so where a row is under `LINE_PAD + TAB_RISE` it stood over the newest line (upstream
    // issue 408). The space is the tab's then, and the window that much taller (`over`) so no line is cut at its top.
    let space = if v.input.is_some() { row.max(LINE_PAD + TAB_RISE) } else { row };
    let over = if lift { space - row } else { 0.0 };
    let lift = if lift { row + space } else { 0.0 };
    let total = chrome() + s.rows * row + over;
    let full = chrome() + s.full * row + over;
    if total < 0.5 {
        // Gone: what sits on it sits on its bottom.
        let at = p.resolve("chat", &p.place("chat"), 0.0);
        let r = Rect::from_min_size(at, vec2(p.room("chat", default_room(p.ctx)).x, 0.0));
        p.this.insert("chat".into(), r);
        p.rooms.insert("chat".into(), Rect::from_min_max(pos2(r.min.x, r.max.y - full), r.max));
        m.chat_edge.set(Some((r, true)));
        return;
    }
    // Whole pixels: an eased height in fractions moved the bottom edge a pixel back and forth as it changed.
    let ppp = p.ctx.pixels_per_point();
    let height = ((chrome() + (s.rows * row).max(0.0) + over) * ppp).round() / ppp;
    // Rounded down, a height with almost no rows can fall a fraction under the chrome.
    let lines_h = (height - chrome()).max(0.0);
    // The lines stand on the window's bottom edge, which stays put while it resizes, on a whole pixel: the layout
    // above them is rounded to pixels from the moving top, which made the text hop a pixel as the height changed.
    let floor = {
        let place = p.place("chat");
        let y = p.resolve("chat", &place, height).y + height - super::ROOM_MARGIN.bottom as f32;
        (y * ppp).round() / ppp
    };
    let mut button = (Rect::NOTHING, false);
    // Below its chrome it folds into its bottom edge, what rides on it going down with it.
    // The hidden tabs out of `p` for the frame (the window's closure can't borrow it), back after.
    let hidden = std::mem::take(p.chat_hidden);
    let r = p.show(
        "chat",
        Show {
            size: default_room(p.ctx),
            resizable: true,
            height: Some(height),
            fold: total / height,
            full: Some(full),
            ..Default::default()
        },
        |ui, room| {
            ui.spacing_mut().item_spacing.y = 0.0;
            button = tabs(ui, m, 1.0, &v.unread, &hidden);
            ui.add_space(GAP);
            let (area, resp) = ui.allocate_exact_size(vec2(ui.available_width(), lines_h), Sense::click_and_drag());
            let wrap = wrap_width(room);
            let input_r = v.input.as_ref().map(|_| {
                Rect::from_min_max(pos2(area.min.x, floor - row - LINE_PAD), pos2(area.max.x, floor + LINE_PAD))
            });
            let base = floor - lift + s.slide as f32 * row / 16.0;
            let top = area.min.y.max(base - s.draw_n as f32 * row);
            // Room left of the lines for the mention mark.
            let clip = Rect::from_min_max(
                pos2(area.min.x - 10.0, top),
                pos2(area.max.x + 8.0, input_r.map_or(floor + if s.slide == 0 { 4.0 } else { 0.0 }, |r| r.min.y)),
            );
            let sel = *m.log_sel.borrow();
            let mut drawn: chatsel::Drawn = Vec::new();
            // The waiting page with newer lines under it: its lines stand where they stood as the newest (not
            // sliding), in a frame that reaches a little around them.
            let held: &[usize] = if v.waiting { &v.held } else { &[] };
            let shown = || v.lines.iter().rev().filter(|l| shows(tab, l.3, battle_in_all));
            let mut pin = Vec::new();
            let mut callout = None;
            let bottom = floor - lift;
            if pinned(shown().map(|l| l.5), held) {
                let band = ui.painter().layout_no_wrap("Hg".into(), font.clone(), Color32::WHITE).mesh_bounds;
                let (mut y, mut reach) = (bottom, (f32::INFINITY, f32::NEG_INFINITY));
                let snap = |v: f32| (v * ppp).round() / ppp;
                for (st, line, c, _, named, k) in shown().filter(|l| held.contains(&l.5)) {
                    let galley = ui.painter().layout_job(line_job((st, m.theme.color("muted")), line, *c, &font, wrap));
                    y -= galley.size().y;
                    let ink = ink(&galley, (band.min.y, band.max.y));
                    let ink = (snap(y + ink.0), snap(y + ink.1));
                    reach = (reach.0.min(ink.0), reach.1.max(ink.1));
                    let wash = (ink.0 - snap(PIN_WASH), ink.1 + snap(PIN_WASH));
                    pin.push((*k, pos2(area.min.x, y), galley, *line, named.then_some(wash)));
                }
                // The same space over the text as under it, in whole pixels (fractions rounded one way above and
                // the other below).
                let r = Rect::from_min_max(
                    pos2(area.min.x - PIN_LEFT, reach.0 - snap(PIN_PAD.y)),
                    pos2(area.max.x + PIN_PAD.x, reach.1 + snap(PIN_PAD.y)),
                );
                // In a window of only the page's rows the frame would reach into the tabs: the page stands that much
                // lower, its frame under them.
                let down = snap((area.min.y - GAP + 1.0 - r.min.y).max(0.0));
                for (k, at, galley, _, wash) in &mut pin {
                    at.y += down;
                    *wash = wash.map(|(top, bottom)| (top + down, bottom + down));
                    drawn.push((*k, *at, galley.clone()));
                }
                callout = Some(r.translate(vec2(0.0, down)));
            }
            // The other lines end above the frame, a gap over it.
            let (clip, pin_h) = match callout {
                Some(r) => (Rect::from_min_max(clip.min, pos2(clip.max.x, r.min.y)), bottom - r.min.y + PIN_GAP),
                None => (clip, 0.0),
            };
            let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
            let mut y = base + s.pending as f32 * row - pin_h;
            let mut newest = None;
            for (st, line, c, mode, named, k) in v.lines.iter().rev() {
                if !shows(tab, *mode, battle_in_all) || (callout.is_some() && held.contains(k)) {
                    continue;
                }
                if y <= clip.min.y {
                    break;
                }
                let galley = painter.layout_job(line_job((st, m.theme.color("muted")), line, *c, &font, wrap));
                y -= galley.size().y;
                if *named {
                    mention_mark(
                        &painter,
                        m,
                        Rect::from_min_size(pos2(area.min.x, y), vec2(galley.size().x, galley.size().y)),
                    );
                }
                if newest.is_none() {
                    newest = galley.rows.last().map(|r| pos2(area.min.x + r.rect().max.x, y + r.rect().center().y));
                }
                let at = pos2(area.min.x, y);
                if let Some(span) = sel.and_then(|s| s.span(*k, galley.text().chars().count())) {
                    chatsel::wash(&painter, m, &galley, at, span);
                }
                // Only lines inside the window's clip take the mouse.
                if at.y + galley.size().y > clip.min.y {
                    drawn.push((*k, at, galley.clone()));
                }
                painter.galley(at, galley.clone(), m.theme.color("text"));
                icons(&painter, m, line, &galley, at);
            }
            chatsel::log_mouse(m, &resp, &drawn);
            if newest.is_none() && tab != 0 {
                empty_tab(&painter, m, tab, pos2(area.min.x, base - row), size);
            }
            // The arrow is drawn past the lines' clip when it is the frame's.
            let mut painter = painter;
            if let Some(r) = callout {
                let bottom = input_r.map_or((floor + 4.0).max(r.max.y + 2.0), |r| r.min.y);
                // As far past the frame's left edge as the lines' clip is past its right one.
                let left = r.min.x - (clip.max.x - r.max.x);
                // The frame's top is in the gap under the tabs when the window is the page's rows.
                let all = Rect::from_min_max(pos2(left, area.min.y.min(r.min.y)), pos2(clip.max.x, bottom));
                painter = ui.painter().with_clip_rect(all.intersect(ui.clip_rect()));
                painter.add(pin_frame(m, r));
                for (k, at, galley, line, named) in &pin {
                    if let Some((top, bottom)) = *named {
                        // Over the text as the frame is, not over the row.
                        let (min, max) = (pos2(at.x, top), pos2(at.x + galley.size().x, bottom));
                        mention_mark(&painter, m, Rect::from_min_max(min, max));
                    }
                    if let Some(span) = sel.and_then(|s| s.span(*k, galley.text().chars().count())) {
                        chatsel::wash(&painter, m, galley, *at, span);
                    }
                    painter.galley(*at, galley.clone(), m.theme.color("text"));
                    icons(&painter, m, line, galley, *at);
                }
                newest = pin.first().and_then(|(_, at, g, _, _)| {
                    g.rows.last().map(|r| pos2(at.x + r.rect().max.x, at.y + r.rect().center().y))
                });
            }
            if v.waiting
                && let Some(at) = newest
            {
                prompt_arrow(&painter, m, pos2(at.x + 4.0, at.y), row, t);
            }
            if let (Some(i), Some(r)) = (&v.input, input_r) {
                input(ui, m, i, t, size, r);
            }
        },
    );
    selected(m, v, tab, battle_in_all);
    chatsel::draw_menu(p.ctx, m);
    if let Some(r) = r {
        m.chat_edge.set(Some((r, false)));
    }
    if button.1 {
        m.chat_settings.set(!m.chat_settings.get());
    }
    *p.chat_hidden = hidden;
    if r.is_some()
        && m.chat_settings.get()
        && settings(p.ctx, m, button.0, p.chat_font, p.battle_in_all, p.condense, p.chat_hidden)
    {
        *p.changed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::{fitting, mentions, pinned, tab_shown};

    /// Tabs past the settings button are left out, but the open one stays (the ones before it give way).
    #[test]
    fn tabs_fit_with_the_open_one() {
        let w = [(0, 50.0), (1, 50.0), (2, 50.0), (3, 50.0)];
        let ids = |v: Vec<(usize, f32)>| v.into_iter().map(|t| t.0).collect::<Vec<_>>();
        assert_eq!(ids(fitting(&w, 0, 1000.0)), [0, 1, 2, 3]);
        assert_eq!(ids(fitting(&w, 1, 160.0)), [0, 1, 2]);
        assert_eq!(ids(fitting(&w, 3, 160.0)), [0, 1, 3]);
        // All stays whatever is hidden.
        let hidden = vec!["All".to_string(), "Say".to_string()];
        assert!(tab_shown(&hidden, 0) && !tab_shown(&hidden, 1) && tab_shown(&hidden, 2));
    }

    /// The waiting page is pinned only once a shown line is newer than it (the lines newest first).
    #[test]
    fn page_pinned_under_newer_lines() {
        // Nothing waits.
        assert!(!pinned([9, 8, 7], &[]));
        // The page is the newest: as it always was.
        assert!(!pinned([8, 7, 6], &[7, 8]));
        // A line came in under it.
        assert!(pinned([9, 8, 7, 6], &[7, 8]));
        // The newer line is one the tab doesn't show (left out of `shown`).
        assert!(!pinned([8, 7, 6], &[7, 8]));
        // The page is no longer among the lines kept.
        assert!(!pinned([9, 8], &[2, 3]));
        assert!(!pinned([], &[2, 3]));
    }

    #[test]
    fn mention_words() {
        assert!(mentions("(Raven) lenon, cure me pls", "Lenon"));
        assert!(mentions("Raven : thanks Lenon!", "Lenon"));
        assert!(!mentions("Raven : Lenonade anyone?", "Lenon"));
        assert!(!mentions("Ninetails : hi", "Nine"));
        assert!(!mentions("anything", ""));
    }
}
