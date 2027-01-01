//! Cross-zone route planning, transit transfers (airships/ferries/home points), turn hints, and ETA estimation.

use super::travel_data;
use crate::client::ground::Ground;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use vana_navigation::{Goal, Terrain};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TravelMode {
    #[default]
    Walk,
    Chocobo,
    Ship,
    Crystal,
}

impl TravelMode {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub zone: u16,
    #[serde(default)]
    pub map: Option<u8>,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub label: String,
    #[serde(default)]
    pub travel: TravelMode,
    #[serde(default)]
    pub bookmark: bool,
    #[serde(default)]
    pub entity: Option<u32>,
    #[serde(default)]
    pub landing: Option<u16>,
    #[serde(default)]
    pub on_foot: bool,
    #[serde(default = "default_true")]
    pub has_coords: bool,
}

fn default_true() -> bool {
    true
}

impl Pin {
    pub fn same_place(&self, other: &Self) -> bool {
        self.zone == other.zone
            && self.map == other.map
            && (self.x - other.x).abs() < 0.01
            && (self.z - other.z).abs() < 0.01
            && self.label == other.label
    }

    pub fn vec3(&self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}

#[derive(Clone, Debug)]
pub struct ZoneLineInfo {
    pub tag: String,
    pub centre: Vec3,
    pub size: Vec3,
    pub corners: [Vec3; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathPoint {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub remaining: f32,
}

impl PathPoint {
    pub fn vec3(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub label: &'static str,
    pub remaining: f32,
    pub index: usize,
}

/// Breadth-first zone route from `from` to `to`. The first hop must exist in `live_tags` and not be in `blocked`.
pub fn zones(from: u16, to: u16, live_tags: &[&str], blocked: &HashSet<u16>) -> Option<Vec<u16>> {
    let live: HashSet<&str> = live_tags.iter().copied().collect();
    let mut queue = VecDeque::new();
    let mut prev: HashMap<u16, u16> = HashMap::new();
    queue.push_back(from);
    prev.insert(from, from);
    while let Some(here) = queue.pop_front() {
        if here == to {
            let mut path = vec![here];
            let mut cur = here;
            while cur != from {
                cur = prev[&cur];
                path.push(cur);
            }
            path.reverse();
            return Some(path);
        }
        for &(token, dest) in travel_data::zone_links(here) {
            if !prev.contains_key(&dest) && (here != from || (live.contains(token) && !blocked.contains(&dest))) {
                prev.insert(dest, here);
                queue.push_back(dest);
            }
        }
    }
    None
}

/// Aim just inside a crossing, including either end of wide exits.
pub fn exits(from: u16, to: u16, lines: &[ZoneLineInfo]) -> Vec<Goal> {
    let mut goals = Vec::new();
    let links = travel_data::zone_links(from);
    for line in lines {
        for &(token, dest) in links {
            if token == line.tag && dest == to {
                let c = line.centre;
                let tol = (line.size.y / 2.0).max(0.5);
                goals.push(Goal { centre: c, tolerance: tol });
                for k in 0..4 {
                    let a = line.corners[k];
                    let b = line.corners[(k + 1) % 4];
                    let p = Vec3::new(c.x * 0.1 + (a.x + b.x) * 0.45, c.y, c.z * 0.1 + (a.z + b.z) * 0.45);
                    goals.push(Goal { centre: p, tolerance: tol });
                }
            }
        }
    }
    goals
}

/// Compare headings across several grid cells; suppress one-cell zigzags.
pub fn turns(path: &[PathPoint]) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::new();
    if path.len() < 3 {
        return out;
    }
    let mut before = 0usize;
    let mut after = 0usize;
    for i in 1..(path.len() - 1) {
        let q = path[i];
        while before + 1 < i && path[before + 1].remaining - q.remaining >= 7.0 {
            before += 1;
        }
        after = after.max(i + 1);
        while after + 1 < path.len() && q.remaining - path[after].remaining < 7.0 {
            after += 1;
        }
        let a = path[before];
        let b = path[after];
        let prev_ok = out.last().is_none_or(|prev| prev.remaining - q.remaining >= 8.0);
        if a.remaining - q.remaining >= 4.0 && q.remaining - b.remaining >= 4.0 && prev_ok {
            let (ax, az) = (q.x - a.x, q.z - a.z);
            let (bx, bz) = (b.x - q.x, b.z - q.z);
            let turn = (ax * bz - az * bx).atan2(ax * bx + az * bz);
            if turn.abs() >= 43.0_f32.to_radians() {
                let label = if turn.abs() > 150.0_f32.to_radians() {
                    "Turn around"
                } else if turn > 0.0 {
                    "Turn left"
                } else {
                    "Turn right"
                };
                out.push(Turn { label, remaining: q.remaining, index: i });
            }
        }
    }
    out
}

pub mod transit {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Ride {
        pub to: u16,
        pub x: f32,
        pub y: f32,
        pub z: f32,
        pub pass: Option<u16>,
        pub boundary: Option<u16>,
        pub label: &'static str,
        pub prompt: Option<&'static str>,
        pub aboard: bool,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Itinerary {
        pub zones: Vec<u16>,
        pub rides: HashMap<usize, Ride>,
        pub landing: Option<u16>,
    }

    #[derive(Clone, Copy, Debug)]
    pub struct HomePoint {
        pub zone: u16,
        pub x: f32,
        pub y: f32,
        pub z: f32,
    }

    fn service(from: u16, to: u16, x: f32, y: f32, z: f32, pass: Option<u16>, boundary: Option<u16>) -> (u16, Ride) {
        let label = if matches!(pass, Some(8 | 9)) { "Airship" } else { "Ferry" };
        (from, Ride { to, x, y, z, pass, boundary, label, prompt: None, aboard: false })
    }

    fn all_ports() -> Vec<(u16, Ride)> {
        vec![
            service(232, 246, -19.0, -8.0, 27.0, Some(8), Some(369)),
            service(236, 246, -62.0, 1.0, -8.0, Some(8), Some(315)),
            service(240, 246, 220.671, -5.898, 114.196, Some(8), Some(416)),
            service(250, 246, -4.0, -3.0, 14.0, Some(9), Some(512)),
            service(246, 232, -76.0, 8.0, 54.0, Some(8), Some(474)),
            service(246, 236, -61.0, 7.0, -54.0, Some(8), Some(475)),
            service(246, 240, 3.0, 7.0, -54.0, Some(8), Some(476)),
            service(246, 250, -12.0, 8.0, 54.0, Some(9), Some(477)),
            service(248, 249, 17.98, -2.39, -58.8, None, None),
            service(249, 248, 7.06, -2.36, 2.49, None, None),
            service(249, 50, 7.06, -2.36, 2.49, Some(781), None),
            service(50, 249, -12.08, 2.0, -143.37, None, None),
            service(50, 53, 12.08, 2.0, 143.39, None, None),
            service(53, 50, 10.05, 2.0, -103.45, None, None),
        ]
    }

    pub fn aboard(zone: u16) -> bool {
        matches!(zone, 46 | 47 | 58 | 59 | 220 | 221 | 223..=228)
    }

    fn pass_name(id: u16) -> Option<&'static str> {
        match id {
            8 => Some("Airship Pass required"),
            9 => Some("Kazham pass required"),
            781 => Some("Boarding Permit required"),
            _ => None,
        }
    }

    fn ride_point(x: f32, y: f32, z: f32, label: &'static str, prompt: &'static str) -> Ride {
        Ride { to: 0, x, y, z, pass: None, boundary: None, label, prompt: Some(prompt), aboard: false }
    }

    pub fn stop(zone: u16, pos: Vec3, sub_area: Option<u16>, pin_zone: u16, ride: Option<&Ride>) -> Option<Ride> {
        if let Some(r) = ride
            && let Some(b) = r.boundary
            && sub_area == Some(b)
        {
            return Some(Ride {
                to: r.to,
                x: pos.x,
                y: pos.y,
                z: pos.z,
                pass: None,
                boundary: r.boundary,
                label: "Airship",
                prompt: Some("Ride Airship"),
                aboard: true,
            });
        }
        let boarding = ride.is_some_and(|r| r.label == "Airship");
        if zone == 240 {
            let along = pos.x - pos.z;
            let across = pos.x + pos.z;
            let dock =
                pos.x > 205.0 && pos.x < 270.0 && pos.z > 48.0 && pos.z < 116.0 && pos.y > -9.0 && along > 108.64;
            let hall = along > 78.38 && along <= 108.64 && (across - 331.94).abs() < 11.0;
            if boarding && ride.is_some_and(|r| r.to == 246) {
                if dock {
                    return Some(ride_point(229.228, -2.523, 74.884, "Airship dock", "Board Airship"));
                }
                if hall {
                    return Some(ride_point(220.671, -5.898, 114.196, "Ticket agent", "Get ticket"));
                }
                return Some(ride_point(203.7, -6.25, 128.3, "Departures", "Enter departures"));
            }
            if pin_zone != 240 {
                if dock && along > 110.76 {
                    return Some(ride_point(211.45, -6.25, 97.86, "Arrivals", "Enter arrivals"));
                }
                if along > 80.35 && along <= 110.76 && (across - 309.31).abs() < 10.0 {
                    return Some(ride_point(196.25, -6.25, 113.1, "Arrivals exit", "Exit arrivals"));
                }
                if hall {
                    return Some(ride_point(206.65, -6.25, 125.25, "Departures exit", "Exit departures"));
                }
            }
        } else if zone == 246 {
            let inside =
                pos.x > -32.0 && pos.x < 23.0 && pos.z < -38.2 && pos.z > -140.0 && pos.y >= 6.0 && pos.y < 14.0;
            let departures = inside && pos.z >= -58.0 && (pos.x - 3.0).abs() < 7.0;
            if boarding && ride.is_some_and(|r| r.to == 240) {
                if inside && pos.z < -58.0 {
                    return Some(ride_point(16.0, 12.0, -117.0, "Airship dock", "Board Airship"));
                }
                if departures {
                    return ride.cloned();
                }
                if !inside {
                    return Some(ride_point(3.0, 8.0, -36.0, "Departures", "Enter departures"));
                }
            }
            if inside && pin_zone != 246 {
                if pos.z < -58.0 {
                    return Some(ride_point(-13.0, 8.0, -60.0, "Arrivals", "Enter arrivals"));
                }
                if departures {
                    return Some(ride_point(3.0, 8.0, -40.0, "Departures exit", "Exit departures"));
                }
                if (pos.x + 13.0).abs() < 7.0 {
                    return Some(ride_point(-13.0, 8.0, -40.0, "Arrivals exit", "Exit arrivals"));
                }
            }
        }
        ride.cloned()
    }

    pub fn prompt(stop: &Ride) -> String {
        if let Some(p) = stop.prompt {
            p.to_string()
        } else if stop.label == "Home Point" {
            "Use Home Point".to_string()
        } else {
            format!("Board {}", stop.label)
        }
    }

    fn visible(ground: &Ground, p: Vec3, stop: &Ride) -> bool {
        (p.y - stop.y).abs() < 2.0
            && ground.raycast(Vec3::new(p.x, p.y - 1.2, p.z), Vec3::new(stop.x, stop.y - 1.2, stop.z)).is_none()
    }

    pub fn at_stop(ground: &Ground, p: Vec3, stop: &Ride) -> bool {
        let is_counter = stop.prompt == Some("Get ticket");
        let threshold = if stop.prompt.is_some() && !is_counter { 1.6 } else { 3.0 };
        let dx = p.x - stop.x;
        let dz = p.z - stop.z;
        dx * dx + dz * dz < threshold * threshold && visible(ground, p, stop)
    }

    pub fn approaches(ground: &Ground, stop: &Ride) -> Vec<Goal> {
        let mut goals = Vec::new();
        let mut add = |x: f32, z: f32| {
            let Some(y) = ground.height(Vec3::new(x, stop.y, z), 2.0) else { return };
            let target = Vec3::new(x, y, z);
            if visible(ground, target, stop) {
                goals.push(Goal { centre: target, tolerance: 1.25 });
            }
        };
        add(stop.x, stop.z);
        let is_counter = stop.prompt == Some("Get ticket");
        let radius = if stop.prompt.is_some() && !is_counter { 0.75 } else { 2.0 };
        for i in 0..8 {
            let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
            add(stop.x + radius * angle.cos(), stop.z + radius * angle.sin());
        }
        goals
    }

    fn search_network(
        from: u16,
        to: u16,
        live_tags: &[&str],
        blocked: &HashSet<u16>,
        connections: &HashMap<u16, Vec<Ride>>,
        keys: Option<&HashSet<u16>>,
    ) -> Option<Itinerary> {
        let live: HashSet<&str> = live_tags.iter().copied().collect();
        struct Node {
            zone: u16,
            ride: Option<Ride>,
            prev: Option<usize>,
        }
        let mut nodes = vec![Node { zone: from, ride: None, prev: None }];
        let mut queue = VecDeque::from([0usize]);
        let mut seen = HashSet::from([from]);

        while let Some(idx) = queue.pop_front() {
            let here = nodes[idx].zone;
            if here == to {
                let mut rev_zones = Vec::new();
                let mut rev_rides = Vec::new();
                let mut cur = Some(idx);
                while let Some(i) = cur {
                    rev_zones.push(nodes[i].zone);
                    rev_rides.push(nodes[i].ride.clone());
                    cur = nodes[i].prev;
                }
                rev_zones.reverse();
                rev_rides.reverse();
                let mut rides = HashMap::new();
                let mut landing = None;
                for (i, r) in rev_rides.into_iter().enumerate() {
                    if let Some(ride) = r
                        && i > 0
                    {
                        if landing.is_none() {
                            landing = Some(rev_zones[i]);
                        }
                        rides.insert(i - 1, ride);
                    }
                }
                return Some(Itinerary { zones: rev_zones, rides, landing });
            }

            if let Some(list) = connections.get(&here) {
                for ride in list {
                    let key_ok = ride.pass.is_none_or(|p| keys.is_none_or(|k| k.contains(&p)));
                    if key_ok && !seen.contains(&ride.to) && !(here == from && blocked.contains(&ride.to)) {
                        seen.insert(ride.to);
                        let next = nodes.len();
                        nodes.push(Node { zone: ride.to, ride: Some(ride.clone()), prev: Some(idx) });
                        queue.push_back(next);
                    }
                }
            }
            for &(token, dest) in travel_data::zone_links(here) {
                if (here != from || live.contains(token))
                    && !seen.contains(&dest)
                    && !(here == from && blocked.contains(&dest))
                {
                    seen.insert(dest);
                    let next = nodes.len();
                    nodes.push(Node { zone: dest, ride: None, prev: Some(idx) });
                    queue.push_back(next);
                }
            }
        }
        None
    }

    pub fn plan(
        from_zone: u16,
        from_pos: Vec3,
        pin: &Pin,
        live_tags: &[&str],
        blocked: &HashSet<u16>,
        key_items: &HashSet<u16>,
        home_points: &[HomePoint],
    ) -> Result<Itinerary, &'static str> {
        let mut connections: HashMap<u16, Vec<Ride>> = HashMap::new();
        if pin.travel == TravelMode::Crystal {
            let mut zones_order = Vec::new();
            let mut nearest: HashMap<u16, HomePoint> = HashMap::new();
            let dist2 = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
            for &hp in home_points {
                if !nearest.contains_key(&hp.zone) {
                    zones_order.push(hp.zone);
                    nearest.insert(hp.zone, hp);
                } else if hp.zone == from_zone
                    && dist2((hp.x, hp.z), (from_pos.x, from_pos.z))
                        < dist2((nearest[&hp.zone].x, nearest[&hp.zone].z), (from_pos.x, from_pos.z))
                {
                    nearest.insert(hp.zone, hp);
                }
            }
            if zones_order.len() < 2 {
                return Err("No registered pair");
            }
            if let Some(p) = nearest.get(&from_zone) {
                let mut out = Vec::new();
                for other in zones_order {
                    if other != from_zone {
                        out.push(Ride {
                            to: other,
                            x: p.x,
                            y: p.y,
                            z: p.z,
                            pass: None,
                            boundary: None,
                            label: "Home Point",
                            prompt: None,
                            aboard: false,
                        });
                    }
                }
                connections.insert(from_zone, out);
            }
        } else {
            for (z, ride) in all_ports() {
                connections.entry(z).or_default().push(ride);
            }
        }

        let keys = if pin.travel == TravelMode::Crystal { None } else { Some(key_items) };
        if let Some(it) = search_network(from_zone, pin.zone, live_tags, blocked, &connections, keys) {
            if it.landing.is_some() {
                return Ok(it);
            }
            return Err("Walking is more direct");
        }

        if pin.travel == TravelMode::Ship
            && let Some(possible) = search_network(from_zone, pin.zone, live_tags, blocked, &connections, None)
        {
            for i in 0..possible.zones.len().saturating_sub(1) {
                if let Some(leg) = possible.rides.get(&i)
                    && let Some(pass) = leg.pass
                    && !key_items.contains(&pass)
                    && let Some(msg) = pass_name(pass)
                {
                    return Err(msg);
                }
            }
        }
        Err("No known connection")
    }
}

pub mod estimate {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Estimate {
        pub yalms: u32,
        pub seconds: Option<u32>,
        pub scope: &'static str,
        pub mounted: bool,
    }

    pub fn format_time(s: u32) -> String {
        if s >= 3600 {
            format!("{}h {:02}m", s / 3600, (s / 60) % 60)
        } else if s >= 60 {
            format!("{}m {:02}s", s / 60, s % 60)
        } else {
            format!("{s}s")
        }
    }

    pub fn label(trip: &Estimate, compact: bool) -> String {
        let time = trip.seconds.map_or_else(String::new, |s| format!("~{} · ", format_time(s)));
        let unit = if compact {
            " y"
        } else if trip.yalms == 1 {
            " yalm"
        } else {
            " yalms"
        };
        let dist = format!("{}{unit}", trip.yalms);
        if compact && matches!(trip.scope, "trip" | "to pin") {
            format!("{time}{dist}")
        } else {
            format!("{time}{dist} · {}", trip.scope)
        }
    }

    pub fn remaining(
        zones: &[u16],
        has_stop: bool,
        has_rides: bool,
        distance: f32,
        path_last: Option<PathPoint>,
        pin: &Pin,
        foot_speed: f32,
        ride_speed: f32,
    ) -> Option<Estimate> {
        if zones.is_empty() {
            return None;
        }
        let chocobo = pin.travel == TravelMode::Chocobo;
        let mut walking = 0.0_f32;
        let mut riding = 0.0_f32;
        let add = |walking: &mut f32, riding: &mut f32, zone: u16, len: f32| {
            if chocobo && travel_data::mount_allowed(zone) {
                *riding += len;
            } else {
                *walking += len;
            }
        };
        let summary = |walking: f32, riding: f32, scope: &'static str| -> Estimate {
            let seconds = if (walking == 0.0 || foot_speed > 0.0) && (riding == 0.0 || ride_speed > 0.0) {
                let w = if walking > 0.0 { walking / foot_speed } else { 0.0 };
                let r = if riding > 0.0 { riding / ride_speed } else { 0.0 };
                Some((w + r).ceil() as u32)
            } else {
                None
            };
            Estimate { yalms: (walking + riding).ceil() as u32, seconds, scope, mounted: riding > 0.0 }
        };

        add(&mut walking, &mut riding, zones[0], distance);
        if has_stop {
            return Some(summary(walking, riding, "to stop"));
        }
        if zones.len() == 1 {
            return Some(summary(walking, riding, if chocobo && riding == 0.0 { "on foot" } else { "to pin" }));
        }
        let leg = summary(walking, riding, "this zone");
        let Some(last) = path_last else { return Some(leg) };
        if has_rides {
            return Some(leg);
        }
        let (mut x, mut z) = (last.x, last.z);
        for i in 0..(zones.len() - 1) {
            let Some((length, ax, az)) = travel_data::nearest_crossing(zones[i], zones[i + 1], x, z) else {
                return Some(leg);
            };
            if i > 0 {
                add(&mut walking, &mut riding, zones[i], length);
            }
            (x, z) = (ax, az);
        }
        if pin.has_coords {
            let tail = ((pin.x - x).powi(2) + (pin.z - z).powi(2)).sqrt();
            add(&mut walking, &mut riding, zones[zones.len() - 1], tail);
        }
        Some(summary(walking, riding, if chocobo && riding == 0.0 { "trip on foot" } else { "trip" }))
    }
}
