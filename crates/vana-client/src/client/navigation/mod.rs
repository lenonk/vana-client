//! Built-in client navigation and pathfinding (guidance only, no autowalk).

pub mod guide;
pub mod panel;
pub mod routes;
pub mod travel_data;

use self::guide::{Guide, GuideMode};
use self::panel::{NearbyActor, PanelAction, PanelState, Tab};
use self::routes::{Pin, TravelMode, ZoneLineInfo};
use super::{EntityKind, World, event};
use crate::dat::names::NameSource as _;
use crate::render::LineVertex;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Default, Serialize, Deserialize)]
struct StoredNav {
    #[serde(default)]
    pins: Vec<Pin>,
    #[serde(default)]
    guide_mode: GuideMode,
}

#[derive(Default)]
pub struct Navigation {
    pub guide: Option<Guide>,
    pub guide_mode: GuideMode,
    pub pins: Vec<Pin>,
    pub panel: PanelState,
    loaded_char: Option<u32>,
}

impl Navigation {
    fn storage_path(char_id: u32) -> PathBuf {
        crate::config::data_dir().join("navigation").join(format!("{char_id}.json"))
    }

    pub fn ensure_loaded(&mut self, char_id: u32) {
        if char_id == 0 || self.loaded_char == Some(char_id) {
            return;
        }
        self.loaded_char = Some(char_id);
        let path = Self::storage_path(char_id);
        if let Ok(bytes) = std::fs::read(&path)
            && let Ok(stored) = serde_json::from_slice::<StoredNav>(&bytes)
        {
            self.pins = stored.pins;
            self.guide_mode = stored.guide_mode;
        }
    }

    fn save_storage(&self, char_id: u32) {
        if char_id == 0 {
            return;
        }
        let path = Self::storage_path(char_id);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let stored = StoredNav { pins: self.pins.clone(), guide_mode: self.guide_mode };
        if let Ok(json) = serde_json::to_vec_pretty(&stored) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn set_destination(&mut self, pin: Pin) {
        self.panel.status_note = None;
        self.guide = Some(Guide::new(pin));
    }

    pub fn clear(&mut self) {
        if let Some(mut g) = self.guide.take() {
            g.cancel();
        }
        self.panel.status_note = None;
    }

    pub fn save_pin(&mut self, char_id: u32, mut pin: Pin) {
        let mut used: HashSet<String> = HashSet::new();
        for old in &mut self.pins {
            if old.zone == pin.zone && old.map == pin.map {
                used.insert(old.label.clone());
                if old.label == pin.label && (old.same_place(&pin) || (!old.bookmark && !pin.bookmark)) {
                    if !old.bookmark || pin.bookmark {
                        *old = pin;
                    }
                    self.save_storage(char_id);
                    return;
                }
            }
        }
        let base = pin.label.clone();
        let mut n = 2;
        while used.contains(&pin.label) {
            pin.label = format!("{base} ({n})");
            n += 1;
        }
        self.pins.insert(0, pin);
        self.save_storage(char_id);
    }

    pub fn delete_pin(&mut self, char_id: u32, idx: usize) {
        if idx < self.pins.len() {
            self.pins.remove(idx);
            self.save_storage(char_id);
        }
    }
}

fn zone_lines_of(w: &World) -> Vec<ZoneLineInfo> {
    w.zone_lines
        .iter()
        .map(|r| {
            let [sx, sy, sz] = r.scale.map(f32::abs);
            let floor = r.pos[1] + sy / 2.0;
            let c = r.corners();
            ZoneLineInfo {
                tag: r.name.chars().take(4).collect(),
                centre: Vec3::new(r.pos[0], r.pos[1], r.pos[2]),
                size: Vec3::new(sx, sy, sz),
                corners: [
                    Vec3::new(c[0][0], floor, c[0][1]),
                    Vec3::new(c[1][0], floor, c[1][1]),
                    Vec3::new(c[2][0], floor, c[2][1]),
                    Vec3::new(c[3][0], floor, c[3][1]),
                ],
            }
        })
        .collect()
}

fn key_items_of(w: &World) -> HashSet<u16> {
    w.key_items
        .iter()
        .enumerate()
        .flat_map(|(k, &word)| {
            (0..32u32).filter(move |b| word & (1 << b) != 0).map(move |b| (k * 32 + b as usize) as u16)
        })
        .collect()
}

pub(super) fn default_pin_label(names: Option<&crate::dat::names::Names>, zone: u16, pos: Vec3) -> String {
    let zname = names.and_then(|n| n.place(zone as u32)).unwrap_or_else(|| "Pin".into());
    format!("{zname} ({:.0}, {:.0})", pos.x, pos.z)
}

fn find_zone_by_arg(arg: &str, w: &World) -> Option<(u16, String)> {
    let q = arg.trim();
    if q.is_empty() {
        return None;
    }
    if let Ok(id) = q.parse::<u16>() {
        let name = w.names.as_ref().and_then(|n| n.place(id as u32)).unwrap_or_else(|| "Unknown".into());
        return Some((id, name));
    }
    let names = w.names.as_ref()?;
    let lower = q.to_ascii_lowercase();
    let mut partial: Option<(u16, String)> = None;
    for id in 1..=299u16 {
        let Some(name) = names.place(id as u32) else { continue };
        let nl = name.to_ascii_lowercase();
        if nl == lower {
            return Some((id, name));
        }
        if partial.is_none() && nl.contains(&lower) {
            partial = Some((id, name));
        }
    }
    partial
}

/// Handles `/gps` text commands without altering any retail command.
pub fn command(w: &mut World, args: &str) {
    w.nav.ensure_loaded(w.my_id);
    let trimmed = args.trim();
    if trimmed.is_empty() {
        w.nav.panel.open = !w.nav.panel.open;
        return;
    }
    let (sub, rest) = trimmed.split_once(char::is_whitespace).unwrap_or((trimmed, ""));
    let rest = rest.trim();
    match sub.to_ascii_lowercase().as_str() {
        "zones" => {
            w.nav.panel.tab = Tab::Zones;
            w.nav.panel.open = true;
        }
        "pins" => {
            w.nav.panel.tab = Tab::Pins;
            w.nav.panel.open = true;
        }
        "clear" => {
            w.nav.clear();
        }
        "zone" => {
            if let Some((id, label)) = find_zone_by_arg(rest, w) {
                w.nav.set_destination(Pin {
                    zone: id,
                    map: None,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    label,
                    travel: w.nav.panel.travel,
                    bookmark: false,
                    entity: None,
                    landing: None,
                    on_foot: false,
                    has_coords: false,
                });
                w.nav.panel.tab = Tab::Route;
                w.nav.panel.open = true;
            } else {
                w.nav.panel.status_note = Some(format!("Unknown zone: {rest}"));
                w.nav.panel.tab = Tab::Zones;
                w.nav.panel.open = true;
            }
        }
        "save" => {
            let label = if rest.is_empty() {
                default_pin_label(w.names.as_deref(), w.pos_zone, w.pos)
            } else {
                rest.to_string()
            };
            w.nav.save_pin(
                w.my_id,
                Pin {
                    zone: w.pos_zone,
                    map: None,
                    x: w.pos.x,
                    y: w.pos.y,
                    z: w.pos.z,
                    label,
                    travel: TravelMode::Walk,
                    bookmark: true,
                    entity: None,
                    landing: None,
                    on_foot: false,
                    has_coords: true,
                },
            );
            w.nav.panel.tab = Tab::Pins;
            w.nav.panel.open = true;
        }
        "go" => {
            let q = rest.to_ascii_lowercase();
            if let Some(pin) = w
                .nav
                .pins
                .iter()
                .find(|p| p.label.to_ascii_lowercase() == q)
                .cloned()
                .or_else(|| w.nav.pins.iter().find(|p| p.label.to_ascii_lowercase().contains(&q)).cloned())
            {
                let mut pin = pin;
                pin.travel = w.nav.panel.travel;
                w.nav.set_destination(pin);
                w.nav.panel.tab = Tab::Route;
            } else {
                w.nav.panel.status_note = Some(format!("Pin not found: {rest}"));
                w.nav.panel.tab = Tab::Pins;
            }
            w.nav.panel.open = true;
        }
        _ => {
            w.nav.panel.open = !w.nav.panel.open;
        }
    }
}

/// Steps active guidance state each world frame (read-only over player/world state; zero movement/input side effects).
pub fn update(w: &mut World) {
    w.nav.ensure_loaded(w.my_id);
    if !w.in_scene() || w.nav.guide.is_none() {
        return;
    }
    let lines = zone_lines_of(w);
    let keys = key_items_of(w);
    let sub_area = w.sub.loading.map(|(id, _)| id as u16).or(w.sub.current.map(|id| id as u16));
    let speed = w.my_motion.speed;
    let foot = super::run_speed(speed, 0);
    let ride = super::run_speed(speed, 5);
    let pos_zone = w.pos_zone;
    let pos = w.pos;
    if let Some(guide) = w.nav.guide.as_mut() {
        guide.update(pos_zone, pos, w.ground.as_ref(), &lines, sub_area, &keys, &[], foot, ride, Instant::now());
    }
}

/// Emits 3D world triangles for the active trail and directional pointer.
pub fn world_shapes(w: &World) -> Vec<LineVertex> {
    if w.ui_hidden || event::cinema(w) || !w.in_scene() {
        return Vec::new();
    }
    let Some(guide) = w.nav.guide.as_ref() else {
        return Vec::new();
    };
    let eye = w.frame.camera.eye;
    guide.world_shapes(w.pos, eye, w.ground.as_ref(), w.nav.guide_mode)
}

/// Draws the `/gps` panel and compact guidance banner.
pub fn ui(ctx: &egui::Context, w: &mut World) {
    if w.ui_hidden || event::cinema(w) || !w.in_scene() {
        return;
    }
    w.nav.ensure_loaded(w.my_id);

    let mut nearby = Vec::new();
    if w.nav.panel.open && w.nav.panel.tab == Tab::Nearby {
        for (&id, e) in &w.entities {
            if id == w.my_id || e.name.is_empty() {
                continue;
            }
            let d = e.pos.distance(w.pos);
            nearby.push(NearbyActor {
                id,
                name: e.name.clone(),
                pos: e.pos,
                distance: d,
                is_player: e.kind == EntityKind::Player,
            });
        }
        nearby.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    }

    let action = panel::draw(
        ctx,
        &mut w.nav.panel,
        w.nav.guide.as_ref(),
        w.nav.guide_mode,
        &w.nav.pins,
        w.pos_zone,
        w.pos,
        w.names.as_deref(),
        &nearby,
    );

    match action {
        PanelAction::None => {}
        PanelAction::Guide(pin) => w.nav.set_destination(pin),
        PanelAction::SavePin(label) => w.nav.save_pin(
            w.my_id,
            Pin {
                zone: w.pos_zone,
                map: None,
                x: w.pos.x,
                y: w.pos.y,
                z: w.pos.z,
                label,
                travel: TravelMode::Walk,
                bookmark: true,
                entity: None,
                landing: None,
                on_foot: false,
                has_coords: true,
            },
        ),
        PanelAction::DeletePin(idx) => w.nav.delete_pin(w.my_id, idx),
        PanelAction::ClearRoute => w.nav.clear(),
        PanelAction::SetGuideMode(mode) => {
            w.nav.guide_mode = mode;
            w.nav.save_storage(w.my_id);
        }
        PanelAction::SetTravelMode(mode) => {
            if let Some(g) = w.nav.guide.as_mut() {
                g.pin.travel = mode;
                g.zone = 0; // Trigger replan on next tick with new travel mode.
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::ground::tests::ground as test_ground;
    use routes::{estimate, transit};
    use std::time::Duration;

    fn sample_pin(zone: u16, x: f32, z: f32, label: &str) -> Pin {
        Pin {
            zone,
            map: None,
            x,
            y: 0.0,
            z,
            label: label.to_string(),
            travel: TravelMode::Walk,
            bookmark: true,
            entity: None,
            landing: None,
            on_foot: false,
            has_coords: true,
        }
    }

    #[test]
    fn zone_routing_respects_live_exits_and_blocked_zones() {
        // South Gustaberg (107) connects to Bastok Mines (234), Bastok Markets (235), North Gustaberg (106), Konschtat (191).
        let live = ["z2z2", "z2z4"]; // Markets (235) and North Gustaberg (106)
        let route = routes::zones(107, 235, &live, &HashSet::new()).unwrap();
        assert_eq!(route, vec![107, 235]);

        // Blocking 235 forces a detour through 106 rather than using the direct 107 -> 235 exit.
        let mut blocked = HashSet::new();
        blocked.insert(235);
        let detour = routes::zones(107, 235, &live, &blocked).unwrap();
        assert_eq!(detour.first(), Some(&107));
        assert_eq!(detour.last(), Some(&235));
        assert_eq!(detour.get(1), Some(&106));
    }

    #[test]
    fn zone_routing_live_filter_and_multi_hop() {
        // Port Windurst (240) -> Windurst Woods (241) -> East Sarutabaruta (116)
        // Find actual live tags from travel_data::zone_links(240)
        let links_240 = travel_data::zone_links(240);
        assert!(!links_240.is_empty());
        let live: Vec<&str> = links_240.iter().map(|&(t, _)| t).collect();
        let route = routes::zones(240, 116, &live, &HashSet::new()).unwrap();
        assert_eq!(route.first(), Some(&240));
        assert_eq!(route.last(), Some(&116));
        assert!(route.len() >= 2);

        // With no live zone lines in current zone, cross-zone route is None.
        assert!(routes::zones(240, 116, &[], &HashSet::new()).is_none());
    }

    #[test]
    fn wide_exit_generates_centre_and_edge_goals() {
        let links = travel_data::zone_links(107);
        let &(tag, dest) = links.first().unwrap();
        let line = ZoneLineInfo {
            tag: tag.to_string(),
            centre: Vec3::new(10.0, 0.0, 20.0),
            size: Vec3::new(8.0, 4.0, 2.0),
            corners: [
                Vec3::new(6.0, 0.0, 19.0),
                Vec3::new(14.0, 0.0, 19.0),
                Vec3::new(14.0, 0.0, 21.0),
                Vec3::new(6.0, 0.0, 21.0),
            ],
        };
        let goals = routes::exits(107, dest, &[line]);
        assert_eq!(goals.len(), 5);
        assert_eq!(goals[0].centre, Vec3::new(10.0, 0.0, 20.0));
    }

    #[test]
    fn turn_hints_detect_90_degree_bends_and_suppress_zigzags() {
        // Straight 10y east (+X), then 10y north (+Z) -> Left turn around (10, 0).
        let mut pts = Vec::new();
        for i in 0..=10 {
            pts.push(routes::PathPoint { x: i as f32, y: 0.0, z: 0.0, remaining: (20 - i) as f32 });
        }
        for j in 1..=10 {
            pts.push(routes::PathPoint { x: 10.0, y: 0.0, z: j as f32, remaining: (10 - j) as f32 });
        }
        let turns = routes::turns(&pts);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].label, "Turn left");
    }

    #[test]
    fn transit_airship_requires_pass_and_handles_terminal_stages() {
        let mut pin = sample_pin(246, 0.0, 0.0, "Port Jeuno");
        pin.travel = TravelMode::Ship;
        let links_240: Vec<&str> = travel_data::zone_links(240).iter().map(|&(t, _)| t).collect();

        // Without Airship Pass (key item 8) and no walking route, refused with clear message.
        let err = transit::plan(240, Vec3::ZERO, &pin, &[], &HashSet::new(), &HashSet::new(), &[]).unwrap_err();
        assert_eq!(err, "Airship Pass required");

        // Kazham (250) cannot be reached on foot from Port Jeuno (246) without Kazham pass (9).
        let mut kazham = sample_pin(250, 0.0, 0.0, "Kazham");
        kazham.travel = TravelMode::Ship;
        let links_246: Vec<&str> = travel_data::zone_links(246).iter().map(|&(t, _)| t).collect();
        let err_kaz =
            transit::plan(246, Vec3::ZERO, &kazham, &links_246, &HashSet::new(), &HashSet::new(), &[]).unwrap_err();
        assert_eq!(err_kaz, "Kazham pass required");

        // With Airship Pass (key item 8): succeeds with Airship ride.
        let keys = HashSet::from([8u16]);
        let it = transit::plan(240, Vec3::ZERO, &pin, &links_240, &HashSet::new(), &keys, &[]).unwrap();
        assert_eq!(it.landing, Some(246));
        let ride = it.rides.get(&0).unwrap();
        assert_eq!(ride.label, "Airship");

        // Port Windurst terminal stages: concourse -> ticket counter -> dock -> aboard.
        let s1 = transit::stop(240, Vec3::new(0.0, 0.0, 0.0), None, 246, Some(ride)).unwrap();
        assert_eq!(s1.prompt, Some("Enter departures"));
        let s2 = transit::stop(240, Vec3::new(210.0, -6.0, 120.0), None, 246, Some(ride)).unwrap();
        assert_eq!(s2.prompt, Some("Get ticket"));
        let s3 = transit::stop(240, Vec3::new(225.0, -2.5, 80.0), None, 246, Some(ride)).unwrap();
        assert_eq!(s3.prompt, Some("Board Airship"));
        let s4 = transit::stop(240, Vec3::new(225.0, -2.5, 80.0), ride.boundary, 246, Some(ride)).unwrap();
        assert!(s4.aboard);
        assert!(transit::aboard(223));
        assert!(!transit::aboard(240));
    }

    #[test]
    fn transit_crystal_uses_nearest_home_point() {
        let mut pin = sample_pin(246, 0.0, 0.0, "Jeuno");
        pin.travel = TravelMode::Crystal;
        let hps = vec![
            transit::HomePoint { zone: 240, x: 100.0, y: 0.0, z: 100.0 },
            transit::HomePoint { zone: 240, x: 5.0, y: 0.0, z: 5.0 },
            transit::HomePoint { zone: 246, x: 0.0, y: 0.0, z: 0.0 },
        ];
        let it = transit::plan(240, Vec3::ZERO, &pin, &[], &HashSet::new(), &HashSet::new(), &hps).unwrap();
        let ride = it.rides.get(&0).unwrap();
        assert_eq!(ride.label, "Home Point");
        assert_eq!((ride.x, ride.z), (5.0, 5.0));
    }

    #[test]
    fn eta_estimate_accounts_for_mount_and_zone_crossings() {
        let mut pin = sample_pin(107, 10.0, 10.0, "South Gustaberg");
        pin.travel = TravelMode::Chocobo;
        // Zone 107 allows mounts.
        let est = estimate::remaining(&[107], false, false, 80.0, None, &pin, 5.0, 8.0).unwrap();
        assert!(est.mounted);
        assert_eq!(est.yalms, 80);
        assert_eq!(est.seconds, Some(10));
        assert_eq!(estimate::label(&est, true), "~10s · 80 y");

        // Zone 240 (Port Windurst) is indoor / no mount.
        let est_foot = estimate::remaining(&[240], false, false, 80.0, None, &pin, 5.0, 8.0).unwrap();
        assert!(!est_foot.mounted);
        assert_eq!(est_foot.seconds, Some(16));
        assert_eq!(est_foot.scope, "on foot");
    }

    #[test]
    fn pin_storage_deduplicates_and_numbers_collisions() {
        let mut nav = Navigation::default();
        nav.save_pin(0, sample_pin(107, 10.0, 20.0, "Camp"));
        nav.save_pin(0, sample_pin(107, 30.0, 40.0, "Camp"));
        assert_eq!(nav.pins.len(), 2);
        assert_eq!(nav.pins[0].label, "Camp (2)");
        assert_eq!(nav.pins[1].label, "Camp");

        // Same place updates in place rather than duplicating.
        nav.save_pin(0, sample_pin(107, 10.0, 20.0, "Camp"));
        assert_eq!(nav.pins.len(), 2);

        nav.delete_pin(0, 0);
        assert_eq!(nav.pins.len(), 1);
    }

    #[test]
    fn guide_plans_and_emits_3d_shapes_without_touching_idle_retail() {
        let floor = [
            Vec3::new(-20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::new(-20.0, 0.0, 20.0),
        ];
        let g = test_ground(&[(floor, Vec3::NEG_Y)]);
        let pin = sample_pin(107, 10.0, 0.0, "Goal");
        let mut guide = Guide::new(pin);
        let now = Instant::now();
        guide.update(107, Vec3::ZERO, Some(&g), &[], None, &HashSet::new(), &[], 5.0, 8.0, now);

        // Wait briefly for the background navigator thread to finish on this tiny flat quad.
        for _ in 0..50 {
            guide.update(107, Vec3::ZERO, Some(&g), &[], None, &HashSet::new(), &[], 5.0, 8.0, Instant::now());
            if guide.path.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(guide.path.is_some(), "expected background path on flat quad");
        assert!(!guide.arrived);

        let eye = Vec3::new(0.0, -5.0, -5.0);
        let shapes_both = guide.world_shapes(Vec3::ZERO, eye, Some(&g), GuideMode::Both);
        assert!(!shapes_both.is_empty());
        assert_eq!(shapes_both.len() % 3, 0);

        let shapes_arrow = guide.world_shapes(Vec3::ZERO, eye, Some(&g), GuideMode::Arrow);
        assert_eq!(shapes_arrow.len(), 12 * 3); // 12 triangles in the 3D arrow prism

        // Walking to the goal marks arrived and stops emitting 3D guidance shapes.
        guide.update(
            107,
            Vec3::new(9.5, 0.0, 0.0),
            Some(&g),
            &[],
            None,
            &HashSet::new(),
            &[],
            5.0,
            8.0,
            Instant::now(),
        );
        assert!(guide.arrived);
        assert!(guide.world_shapes(Vec3::new(9.5, 0.0, 0.0), eye, Some(&g), GuideMode::Both).is_empty());
    }
}
