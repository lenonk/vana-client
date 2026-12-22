//! VR: the modern layer's part of the UI's pieces (render/vrui.rs). Its shapes are copied by layer before egui drains
//! them, each layer put in its panel's piece, and moved into that piece's atlas cell.

use crate::render::vrui::{self, Part, Piece};
use egui::epaint::ClippedShape;
use egui::{LayerId, Order};
use std::collections::HashMap;

const ORDERS: [Order; 5] = [Order::Background, Order::Middle, Order::Foreground, Order::Tooltip, Order::Debug];

/// One layer's shapes, the piece they go to, and its panel's id when it is one.
pub type Layer = (Piece, Option<String>, Vec<ClippedShape>);

/// This frame's shapes by layer in draw order, each with its piece: a modern panel's by its id (`names`), the
/// background's (the mods' HUD drawing) hidden, any other layer the piece its middle falls in (a popup over the chat),
/// else the menus'.
pub fn capture(ctx: &egui::Context, names: &HashMap<LayerId, String>) -> Vec<Layer> {
    let mut order: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    if !order.contains(&LayerId::background()) {
        order.insert(0, LayerId::background());
    }
    let mut layers: Vec<(Option<Piece>, Option<String>, Vec<ClippedShape>)> = Vec::new();
    for o in ORDERS {
        for &l in order.iter().filter(|l| l.order == o) {
            let Some(mut shapes) = ctx.graphics(|g| g.get(l).map(|p| p.all_entries().cloned().collect::<Vec<_>>()))
            else {
                continue;
            };
            if shapes.is_empty() {
                continue;
            }
            if let Some(t) = ctx.layer_transform_to_global(l) {
                shapes.iter_mut().for_each(|s| s.transform(t));
            }
            let piece = match names.get(&l) {
                Some(n) => Some(vrui::of(n)),
                None if l == LayerId::background() => Some(Piece::Hidden),
                None => None,
            };
            layers.push((piece, names.get(&l).cloned(), shapes));
        }
    }
    let mut rects: [Option<[f32; 4]>; vrui::DRAWN.len()] = Default::default();
    for (p, _, shapes) in &layers {
        if let Some(r) = p.and_then(|p| rects.get_mut(p.index())) {
            shapes.iter().filter_map(bounds).for_each(|b| vrui::grow(r, b));
        }
    }
    layers
        .into_iter()
        .map(|(p, name, shapes)| {
            let p = p.unwrap_or_else(|| {
                let mut b = None;
                shapes.iter().filter_map(bounds).for_each(|r| vrui::grow(&mut b, r));
                let inside =
                    |r: &[f32; 4], (x, y): (f32, f32)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3];
                b.and_then(|b| {
                    let mid = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
                    rects.iter().position(|r| r.is_some_and(|r| inside(&r, mid))).map(Piece::from_index)
                })
                .unwrap_or(Piece::Menu)
            });
            (p, name, shapes)
        })
        .collect()
}

/// What a shape covers (points), inside its clip. An empty one (a blank text's bounds are unbounded) covers nothing,
/// not its whole clip.
fn bounds(s: &ClippedShape) -> Option<[f32; 4]> {
    let r = s.transform_after_tessellation * s.shape.visual_bounding_rect();
    if !r.is_finite() || !r.is_positive() {
        return None;
    }
    let r = r.intersect(s.clip_rect);
    (r.is_positive() && r.is_finite()).then(|| [r.min.x, r.min.y, r.width(), r.height()])
}

/// A box drawn this frame: its piece, its window's name, its rect.
pub type Box = (Piece, String, [f32; 4]);

/// The layers' shapes moved into their pieces' cells of the atlas (the UI `size` pixels, `ppp` pixels a point), and
/// each layer's drawn box (window pixels).
pub fn into_cells(layers: Vec<Layer>, ppp: f32, size: [u32; 2]) -> (Vec<ClippedShape>, Vec<Box>) {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32) / ppp);
    let mut boxes = Vec::new();
    let mut out = Vec::new();
    for (piece, name, shapes) in layers {
        if piece == Piece::Hidden {
            continue;
        }
        let mut rect = None;
        let at = vrui::cell(piece.index(), size);
        let to = egui::emath::TSTransform::from_translation(egui::vec2(at[0] as f32, at[1] as f32) / ppp);
        for mut s in shapes {
            s.clip_rect = s.clip_rect.intersect(screen);
            if !s.clip_rect.is_positive() {
                continue;
            }
            if let Some(b) = bounds(&s) {
                vrui::grow(&mut rect, b.map(|v| v * ppp));
            }
            s.transform(to);
            out.push(s);
        }
        if let Some(r) = rect {
            boxes.push((piece, name.unwrap_or_default(), r));
        }
    }
    (out, boxes)
}

/// The windows waiting on an answer (they come to the middle).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    None,
    /// Every window of the piece (the chat while typed in).
    Piece(Piece),
    /// One window: a modern panel's id or a retail window's name.
    Window(&'static str),
}

impl Input {
    pub fn takes(&self, piece: Piece, name: &str) -> bool {
        match self {
            Input::None => false,
            Input::Piece(p) => *p == piece,
            Input::Window(n) => *n == name,
        }
    }
}

/// The parts shown and their rects in the atlas (pixels): the retail windows' boxes (`retail`, layout pixels, `k`
/// window pixels each) and the modern layer's (`modern`, window pixels), the ones near each other in a piece joined,
/// a little grown, kept in the cell. A part takes the keys when a box in it is one `input` names.
pub fn parts(
    retail: &[Box],
    k: [f32; 2],
    modern: &[Box],
    size: [u32; 2],
    input: impl Fn(Piece, &str) -> bool,
) -> Vec<Part> {
    const PAD: f32 = 2.0;
    const GAP: f32 = 6.0;
    let cell = [0.0, 0.0, size[0] as f32, size[1] as f32];
    let mut out = Vec::new();
    for (i, piece) in vrui::DRAWN.iter().enumerate() {
        let scaled = retail
            .iter()
            .filter(|b| b.0 == *piece)
            .map(|b| (b, [b.2[0] * k[0], b.2[1] * k[1], b.2[2] * k[0], b.2[3] * k[1]]));
        let boxes: Vec<_> = scaled.chain(modern.iter().filter(|b| b.0 == *piece).map(|b| (b, b.2))).collect();
        let at = vrui::cell(i, size);
        // The windows with the keys are joined only with each other: the rest stay behind when they move.
        let merged = [false, true].map(|keyed| {
            let rects = boxes.iter().filter(|(b, _)| input(b.0, &b.1) == keyed).map(|(_, r)| *r).collect();
            vrui::merge(rects, GAP).into_iter().map(move |r| (r, keyed))
        });
        for (r, input) in merged.into_iter().flatten() {
            let Some(r) = vrui::clip([r[0] - PAD, r[1] - PAD, r[2] + 2.0 * PAD, r[3] + 2.0 * PAD], cell) else {
                continue;
            };
            let (x0, y0) = (r[0].floor() as u32, r[1].floor() as u32);
            let (x1, y1) = ((r[0] + r[2]).ceil() as u32, (r[1] + r[3]).ceil() as u32);
            if x1 > x0 && y1 > y0 {
                out.push(Part { piece: *piece, rect: [at[0] + x0, at[1] + y0, x1 - x0, y1 - y0], input, tip: None });
            }
        }
    }
    out
}

/// The piece whose part holds the point (window pixels).
pub fn piece_at(parts: &[Part], size: [u32; 2], p: (f32, f32)) -> Option<usize> {
    parts.iter().filter(|p| p.tip.is_none()).find_map(|Part { piece, rect: r, .. }| {
        let at = vrui::cell(piece.index(), size);
        let (x, y) = (r[0] as f32 - at[0] as f32, r[1] as f32 - at[1] as f32);
        (p.0 >= x && p.1 >= y && p.0 < x + r[2] as f32 && p.1 < y + r[3] as f32).then_some(piece.index())
    })
}

/// The pointer's part: its sprite (`sprite`, window pixels) drawn into the cell where the parts are least in its way
/// (none, mostly), pointing at `tip`. None when it is off the window.
pub fn pointer(parts: &[Part], size: [u32; 2], sprite: [f32; 4], tip: [f32; 2]) -> Option<Part> {
    let r = vrui::clip(sprite, [0.0, 0.0, size[0] as f32, size[1] as f32])?;
    let in_way = |piece: Piece| {
        let at = vrui::cell(piece.index(), size);
        let on =
            |p: &Part| [(p.rect[0] - at[0]) as f32, (p.rect[1] - at[1]) as f32, p.rect[2] as f32, p.rect[3] as f32];
        let area = |c: Option<[f32; 4]>| c.map_or(0.0, |c| c[2] * c[3]);
        parts.iter().filter(|p| p.piece == piece).map(|p| area(vrui::clip(r, on(p)))).sum::<f32>()
    };
    let piece = vrui::DRAWN.into_iter().min_by(|a, b| in_way(*a).total_cmp(&in_way(*b)))?;
    let at = vrui::cell(piece.index(), size);
    let (x0, y0) = (r[0].floor() as u32, r[1].floor() as u32);
    let (x1, y1) = ((r[0] + r[2]).ceil() as u32, (r[1] + r[3]).ceil() as u32);
    (x1 > x0 && y1 > y0).then_some(Part {
        piece,
        rect: [at[0] + x0, at[1] + y0, x1 - x0, y1 - y0],
        input: false,
        tip: Some(tip),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_text_covers_nothing() {
        // A panel's blank line (the Location panel's zone name in the Mog House) is no box over the whole clip.
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 500.0));
            let shape = |t: &str| {
                let g =
                    ui.fonts_mut(|f| f.layout_no_wrap(t.to_string(), egui::FontId::default(), egui::Color32::WHITE));
                ClippedShape {
                    clip_rect: screen,
                    shape: egui::Shape::galley(egui::pos2(100.0, 100.0), g, egui::Color32::WHITE),
                    transform_after_tessellation: Default::default(),
                }
            };
            assert_eq!(bounds(&shape("")), None);
            let b = bounds(&shape("Mog House")).unwrap();
            assert!(b[0] >= 100.0 && b[2] < 200.0 && b[3] < 40.0, "{b:?}");
        });
    }

    #[test]
    fn parts_join_both_layers_in_their_cells() {
        let size = [1000, 500];
        let b = |p, n: &str, r| (p, n.to_string(), r);
        let retail = [b(Piece::Hud, "", [10.0, 10.0, 50.0, 20.0])];
        let modern = [
            b(Piece::Hud, "", [100.0, 40.0, 10.0, 10.0]),
            b(Piece::Party, "keyed", [900.0, 400.0, 200.0, 200.0]),
            b(Piece::Hud, "", [600.0, 300.0, 10.0, 10.0]),
            b(Piece::Hud, "keyed", [110.0, 40.0, 10.0, 10.0]),
        ];
        let p = parts(&retail, [2.0, 2.0], &modern, size, |_, n| n == "keyed");
        let part = |piece, rect, input| Part { piece, rect, input, tip: None };
        // The HUD's cell is the second across: its retail box doubled, joined with the modern one it meets, grown by 2;
        // the far one a part of its own; the one with the keys apart though it touches.
        assert_eq!(p[0], part(Piece::Hud, [1018, 18, 104, 44], false));
        assert_eq!(p[1], part(Piece::Hud, [1598, 298, 14, 14], false));
        assert_eq!(p[2], part(Piece::Hud, [1108, 38, 14, 14], true));
        // The party's runs off the screen: kept in its cell (the first of the second row).
        assert_eq!(p[3], part(Piece::Party, [898, 898, 102, 102], true));
        assert_eq!(piece_at(&p, size, (50.0, 30.0)), Some(Piece::Hud.index()));
        assert_eq!(piece_at(&p, size, (500.0, 30.0)), None);
    }

    #[test]
    fn the_pointer_goes_to_a_cell_with_nothing_in_its_way() {
        let size = [1000, 500];
        let part = |piece, rect| Part { piece, rect, input: false, tip: None };
        // Something in the menu's cell and the HUD's at the spot: the party's cell takes it.
        let parts = [part(Piece::Menu, [90, 90, 50, 50]), part(Piece::Hud, [1100, 100, 10, 10])];
        let p = pointer(&parts, size, [100.0, 100.0, 20.5, 30.0], [100.0, 100.0]).unwrap();
        assert_eq!((p.piece, p.rect, p.tip), (Piece::Party, [100, 600, 21, 30], Some([100.0, 100.0])));
        // Off the window's edge: cut to it; wholly off: none.
        assert_eq!(pointer(&[], size, [990.0, 0.0, 20.0, 30.0], [990.0, 0.0]).unwrap().rect, [990, 0, 10, 30]);
        assert_eq!(pointer(&[], size, [1990.0, 0.0, 20.0, 30.0], [1990.0, 0.0]), None);
    }
}
