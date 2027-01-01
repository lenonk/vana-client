//! Egui Navigator (/gps) panel and compact in-world guidance banner (guidance only, no autowalk).

use super::guide::{Guide, GuideMode};
use super::routes::{Pin, TravelMode, estimate};
use crate::dat::names::{NameSource as _, Names};
use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Zones,
    Nearby,
    Pins,
    Route,
}

#[derive(Clone, Debug)]
pub struct NearbyActor {
    pub id: u32,
    pub name: String,
    pub pos: Vec3,
    pub distance: f32,
    pub is_player: bool,
}

#[derive(Default)]
pub struct PanelState {
    pub open: bool,
    pub tab: Tab,
    pub search: String,
    pub pin_name: String,
    pub travel: TravelMode,
    pub status_note: Option<String>,
}

pub enum PanelAction {
    None,
    Guide(Pin),
    SavePin(String),
    DeletePin(usize),
    ClearRoute,
    SetGuideMode(GuideMode),
    SetTravelMode(TravelMode),
}

pub fn draw(
    ctx: &egui::Context,
    state: &mut PanelState,
    guide: Option<&Guide>,
    guide_mode: GuideMode,
    pins: &[Pin],
    zone: u16,
    pos: Vec3,
    names: Option<&Names>,
    nearby: &[NearbyActor],
) -> PanelAction {
    let mut action = PanelAction::None;

    if let Some(g) = guide {
        egui::Area::new(egui::Id::unique("vana_nav_banner"))
            .anchor(egui::Align2::CENTER_TOP, [0.0, 14.0])
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::window(ui.style())
                    .fill(egui::Color32::from_rgba_unmultiplied(16, 20, 28, 220))
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(76, 218, 247)))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(egui::RichText::new(&g.pin.label).color(egui::Color32::from_rgb(255, 224, 130)));
                            ui.separator();
                            if let Some(est) = &g.estimate {
                                ui.label(estimate::label(est, true));
                            } else if let Some(d) = g.distance {
                                ui.label(format!("{} y", d.ceil() as u32));
                            } else {
                                ui.label(&g.status);
                            }
                            if let Some(next_turn) = g.turns.iter().find(|t| t.index >= g.index)
                                && let Some(cur) = g.path.as_ref().and_then(|p| p.get(g.index))
                            {
                                let ahead = (cur.remaining - next_turn.remaining).max(0.0);
                                if ahead < 30.0 {
                                    ui.separator();
                                    ui.colored_label(
                                        egui::Color32::from_rgb(76, 218, 247),
                                        format!("{} in {} y", next_turn.label, ahead.ceil() as u32),
                                    );
                                }
                            } else if !g.status.is_empty() && g.status != "Follow guide" {
                                ui.separator();
                                ui.label(&g.status);
                            }
                            if ui.small_button("GPS").clicked() {
                                state.open = !state.open;
                            }
                            if ui.small_button("Clear").clicked() {
                                action = PanelAction::ClearRoute;
                            }
                        });
                    });
            });
    }

    if !state.open {
        return action;
    }

    let mut open = state.open;
    egui::Window::new("Navigator (/gps)")
        .open(&mut open)
        .default_width(360.0)
        .default_height(420.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.tab, Tab::Zones, "Zones");
                ui.selectable_value(&mut state.tab, Tab::Nearby, "Nearby");
                ui.selectable_value(&mut state.tab, Tab::Pins, "Pins");
                ui.selectable_value(&mut state.tab, Tab::Route, "Route");
            });
            ui.separator();

            ui.horizontal(|ui| {
                ui.label("Travel:");
                for (mode, label) in [
                    (TravelMode::Walk, "Walk"),
                    (TravelMode::Chocobo, "Mount"),
                    (TravelMode::Ship, "Ship"),
                    (TravelMode::Crystal, "Crystal"),
                ] {
                    if ui.selectable_label(state.travel == mode, label).clicked() {
                        state.travel = mode;
                        action = PanelAction::SetTravelMode(mode);
                    }
                }
            });

            if let Some(note) = &state.status_note {
                ui.colored_label(egui::Color32::from_rgb(255, 190, 90), note);
            }
            ui.separator();

            match state.tab {
                Tab::Zones => {
                    ui.horizontal(|ui| {
                        ui.label("Search:");
                        ui.text_edit_singleline(&mut state.search);
                    });
                    let q = state.search.trim().to_ascii_lowercase();
                    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                        for id in 1..=299u16 {
                            let zname = names.and_then(|n| n.place(id as u32)).unwrap_or_default();
                            if zname.is_empty() {
                                continue;
                            }
                            if !q.is_empty() && !zname.to_ascii_lowercase().contains(&q) && id.to_string() != q {
                                continue;
                            }
                            ui.horizontal(|ui| {
                                ui.label(format!("{id:3}: {zname}"));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Guide").clicked() {
                                        action = PanelAction::Guide(Pin {
                                            zone: id,
                                            map: None,
                                            x: 0.0,
                                            y: 0.0,
                                            z: 0.0,
                                            label: zname.clone(),
                                            travel: state.travel,
                                            bookmark: false,
                                            entity: None,
                                            landing: None,
                                            on_foot: false,
                                            has_coords: false,
                                        });
                                        state.tab = Tab::Route;
                                    }
                                });
                            });
                        }
                    });
                }
                Tab::Nearby => {
                    ui.horizontal(|ui| {
                        ui.label("Search:");
                        ui.text_edit_singleline(&mut state.search);
                    });
                    let q = state.search.trim().to_ascii_lowercase();
                    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                        for a in nearby {
                            if !q.is_empty() && !a.name.to_ascii_lowercase().contains(&q) {
                                continue;
                            }
                            ui.horizontal(|ui| {
                                let kind = if a.is_player { "[PC]" } else { "[NPC]" };
                                ui.label(format!("{kind} {} ({:.0} y)", a.name, a.distance));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Guide").clicked() {
                                        action = PanelAction::Guide(Pin {
                                            zone,
                                            map: None,
                                            x: a.pos.x,
                                            y: a.pos.y,
                                            z: a.pos.z,
                                            label: a.name.clone(),
                                            travel: state.travel,
                                            bookmark: false,
                                            entity: Some(a.id),
                                            landing: None,
                                            on_foot: false,
                                            has_coords: true,
                                        });
                                        state.tab = Tab::Route;
                                    }
                                });
                            });
                        }
                    });
                }
                Tab::Pins => {
                    ui.horizontal(|ui| {
                        ui.label("Pin name:");
                        ui.text_edit_singleline(&mut state.pin_name);
                        if ui.button("Save Here").clicked() {
                            let name = state.pin_name.trim().to_string();
                            let label = if name.is_empty() { super::default_pin_label(names, zone, pos) } else { name };
                            state.pin_name.clear();
                            action = PanelAction::SavePin(label);
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        for (idx, p) in pins.iter().enumerate() {
                            let zname = names.and_then(|n| n.place(p.zone as u32)).unwrap_or_else(|| "Unknown".into());
                            ui.horizontal(|ui| {
                                ui.label(format!("{} — {} ({:.0}, {:.0})", p.label, zname, p.x, p.z));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Del").clicked() {
                                        action = PanelAction::DeletePin(idx);
                                    }
                                    if ui.small_button("Guide").clicked() {
                                        let mut pin = p.clone();
                                        pin.travel = state.travel;
                                        action = PanelAction::Guide(pin);
                                        state.tab = Tab::Route;
                                    }
                                });
                            });
                        }
                    });
                }
                Tab::Route => {
                    ui.horizontal(|ui| {
                        ui.label("Display:");
                        if ui.button(guide_mode.label()).clicked() {
                            action = PanelAction::SetGuideMode(guide_mode.next());
                        }
                    });
                    ui.separator();
                    if let Some(g) = guide {
                        ui.strong(&g.pin.label);
                        ui.label(format!("Status: {}", g.status));
                        if let Some(est) = &g.estimate {
                            ui.label(format!("Estimate: {}", estimate::label(est, false)));
                        }
                        if !g.zones.is_empty() {
                            let route_str: Vec<String> = g
                                .zones
                                .iter()
                                .map(|&z| names.and_then(|n| n.place(z as u32)).unwrap_or_else(|| "?".into()))
                                .collect();
                            ui.label(format!("Zones: {}", route_str.join(" → ")));
                        }
                        ui.separator();
                        egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                            for t in &g.turns {
                                ui.label(format!("• {} ({:.0} y remaining)", t.label, t.remaining));
                            }
                        });
                        if ui.button("Clear Guidance").clicked() {
                            action = PanelAction::ClearRoute;
                        }
                    } else {
                        ui.label("No active route. Pick a zone, nearby actor, or saved pin.");
                    }
                }
            }
        });
    state.open = open;

    action
}
