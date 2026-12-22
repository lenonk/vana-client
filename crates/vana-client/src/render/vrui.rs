//! VR: the UI taken apart into windows, each shown on its own panel at its place in the layout (xr/panel.rs wraps
//! the window round the head). The UI is drawn as for the window, then again into a VR atlas of 2 x 2 cells the
//! window's size, one piece per cell at its window place, so a panel shows only its own windows. The window and the
//! saved layout are untouched.

/// Which cell of the atlas a window is drawn in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
#[repr(u8)]
pub enum Piece {
    /// Menus, prompts, mod windows and everything not named below.
    #[default]
    Menu = 0,
    /// The target, the cast bar, status icons.
    Hud = 1,
    Party = 2,
    /// Comes to the front while its line is typed in.
    Chat = 3,
    /// Drawn over the world, wrong on a panel: not shown in VR (yet).
    Hidden = 4,
}

/// A part shown in VR: its piece, its rect in the atlas, whether it takes the keys (it comes to the middle).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub piece: Piece,
    pub rect: [u32; 4],
    pub input: bool,
    /// The pointer's part: where it points (window pixels).
    pub tip: Option<[f32; 2]>,
}

/// The pieces drawn into the atlas, by cell.
pub const DRAWN: [Piece; 4] = [Piece::Menu, Piece::Hud, Piece::Party, Piece::Chat];

impl Piece {
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Piece {
        DRAWN.get(i).copied().unwrap_or(Piece::Hidden)
    }
}

/// The piece of a window by name: a modern panel's id or a retail window's ("menu    ptw0").
pub fn of(name: &str) -> Piece {
    let n = name.strip_prefix("menu").map_or(name, str::trim_start).trim_end();
    match n {
        "status" | "target" | "focus" | "cast" | "pending" | "countdown" | "objective" => Piece::Hud,
        "targetwi" | "casttime" | "cnttime" | "buff" | "gaugewin" | "eventtim" | "holdtime" => Piece::Hud,
        "party" | "alliance1" | "alliance2" | "raid1" | "raid2" | "ptcbgwin" => Piece::Party,
        n if n.starts_with("ptw") => Piece::Party,
        "chat" | "where" | "favourites" | "logwindo" | "msgline" | "inline" | "fep" => Piece::Chat,
        // The modern chat line's popups: the command hint, the auto-translate list, the settings.
        "command hint" | "fep list" | "chat settings" => Piece::Chat,
        // Damage numbers float over the world; the top bar has no place in a headset.
        "dmgnum" | "titlewin" | "helpwind" | "netstat" | "netbar" | "netmeter" => Piece::Hidden,
        // A Lua mod's HUD drawing, often over the world (its windows, "mod:", stay).
        n if n.starts_with("hud:") => Piece::Hidden,
        _ => Piece::Menu,
    }
}

/// The window a HUD text slot (screens::hud_screen) is drawn in.
pub fn slot_window(what: &str) -> Option<&'static str> {
    Some(match what {
        "chat log lines" => "menu    logwindo",
        "help line" => "menu    helpwind",
        "target name" => "menu    targetwi",
        "member name" | "HP" | "MP" | "member away" => "menu    ptw0",
        w if w.starts_with("ally ") => "menu    raid1",
        _ => return None,
    })
}

/// Piece `i`'s cell origin in an atlas of 2 x 2 cells `size` big.
pub fn cell(i: usize, size: [u32; 2]) -> [u32; 2] {
    [(i as u32 % 2) * size[0], (i as u32 / 2) * size[1]]
}

/// The atlas's size for a UI `size` big.
pub fn atlas_size(size: [u32; 2]) -> [u32; 2] {
    [size[0] * 2, size[1] * 2]
}

/// A rect (x, y, w, h) grown to take in `r`.
pub fn grow(acc: &mut Option<[f32; 4]>, r: [f32; 4]) {
    if r[2] <= 0.0 || r[3] <= 0.0 {
        return;
    }
    *acc = Some(match *acc {
        None => r,
        Some(a) => {
            let (x0, y0) = (a[0].min(r[0]), a[1].min(r[1]));
            let (x1, y1) = ((a[0] + a[2]).max(r[0] + r[2]), (a[1] + a[3]).max(r[1] + r[3]));
            [x0, y0, x1 - x0, y1 - y0]
        }
    });
}

/// `r` cut to `c`; None when nothing is left.
pub fn clip(r: [f32; 4], c: [f32; 4]) -> Option<[f32; 4]> {
    let (x0, y0) = (r[0].max(c[0]), r[1].max(c[1]));
    let (x1, y1) = ((r[0] + r[2]).min(c[0] + c[2]), (r[1] + r[3]).min(c[1] + c[3]));
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

/// Boxes that overlap or come within `gap` of each other joined into one (a popup with its window).
pub fn merge(mut rects: Vec<[f32; 4]>, gap: f32) -> Vec<[f32; 4]> {
    let near = |a: &[f32; 4], b: &[f32; 4]| {
        a[0] - gap < b[0] + b[2] && b[0] - gap < a[0] + a[2] && a[1] - gap < b[1] + b[3] && b[1] - gap < a[1] + a[3]
    };
    let mut i = 0;
    while i < rects.len() {
        match (i + 1..rects.len()).find(|&j| near(&rects[i], &rects[j])) {
            Some(j) => {
                let b = rects.swap_remove(j);
                let mut a = Some(rects[i]);
                grow(&mut a, b);
                rects[i] = a.unwrap_or(b);
                // Grown, it may now reach one passed over: look again from the start.
                i = 0;
            }
            None => i += 1,
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_go_to_their_pieces() {
        assert_eq!(of("party"), Piece::Party);
        assert_eq!(of("menu    ptw0    "), Piece::Party);
        assert_eq!(of("menu    logwindo"), Piece::Chat);
        assert_eq!(of("hud:zone-banner:hud"), Piece::Hidden);
        assert_eq!(of("mod:hotbar:bars"), Piece::Menu);
        assert_eq!(of("helpwind"), Piece::Hidden);
        assert_eq!(of("menu    shopbuy"), Piece::Menu);
        assert_eq!(of("command"), Piece::Menu);
        assert_eq!(of("command hint"), Piece::Chat);
    }

    #[test]
    fn rects_grow_and_clip() {
        let mut a = None;
        grow(&mut a, [10.0, 10.0, 5.0, 5.0]);
        grow(&mut a, [0.0, 20.0, 2.0, 2.0]);
        grow(&mut a, [50.0, 50.0, 0.0, 9.0]);
        assert_eq!(a, Some([0.0, 10.0, 15.0, 12.0]));
        assert_eq!(clip([0.0, 0.0, 10.0, 10.0], [5.0, 5.0, 10.0, 10.0]), Some([5.0, 5.0, 5.0, 5.0]));
        assert_eq!(clip([0.0, 0.0, 4.0, 4.0], [5.0, 5.0, 10.0, 10.0]), None);
        assert_eq!(cell(3, [100, 50]), [100, 50]);
    }

    #[test]
    fn near_boxes_join() {
        let m = merge(vec![[0.0, 0.0, 10.0, 10.0], [50.0, 0.0, 10.0, 10.0], [12.0, 5.0, 36.0, 2.0]], 4.0);
        // The middle one comes within 4 of both: all three one box.
        assert_eq!(m, vec![[0.0, 0.0, 60.0, 10.0]]);
        let m = merge(vec![[0.0, 0.0, 10.0, 10.0], [50.0, 0.0, 10.0, 10.0]], 4.0);
        assert_eq!(m.len(), 2);
    }
}
