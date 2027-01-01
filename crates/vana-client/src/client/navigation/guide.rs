//! Background path planner, active route guide state machine, and 3D trail/arrow geometry.

use super::routes::{self, PathPoint, Pin, TravelMode, Turn, ZoneLineInfo, estimate, transit};
use crate::client::ground::Ground;
use crate::render::LineVertex;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};
use vana_navigation::{Goal, Progress, Search, Terrain};

impl Terrain for Ground {
    fn height(&self, p: Vec3, step: f32) -> Option<f32> {
        self.settle(p.x, p.z, p.y).filter(|y| (y - p.y).abs() <= step)
    }

    fn traverse(&self, from: Vec3, to: Vec3) -> Option<Vec3> {
        if from.distance_squared(to) > 64.0 {
            return None;
        }
        let got = self.walk(from, to, 1.2);
        let diff = got - to;
        let on_step = diff.x.hypot(diff.z) < 0.02 && diff.y.abs() <= 0.30;
        (diff.length() < 0.12 || on_step).then_some(got)
    }
}

struct Preview<'a>(&'a Ground);

impl Terrain for Preview<'_> {
    fn height(&self, p: Vec3, step: f32) -> Option<f32> {
        self.0.height(p, step)
    }

    fn traverse(&self, from: Vec3, to: Vec3) -> Option<Vec3> {
        self.0.route_probe(from, to)
    }
}

fn run_plan(ground: &Ground, start: Vec3, goals: Vec<Goal>, rejoin: bool, stop: &AtomicBool) -> Option<Vec<Vec3>> {
    let cancelled = || stop.load(Ordering::Relaxed);
    let slice = Duration::from_millis(2);
    if !rejoin && goals.iter().all(|g| start.distance(g.centre) >= 80.0) {
        let mut trial = Search::new(start, goals.clone());
        let preview = Preview(ground);
        while !cancelled() {
            if let Progress::Finished(candidate) = trial.advance(&preview, slice) {
                if let Some(path) = candidate
                    && let Some(checked) = vana_navigation::validate(ground, &path, cancelled)
                {
                    return Some(checked);
                }
                break;
            }
        }
    }
    let mut search = if rejoin { Search::rejoin(start, goals) } else { Search::new(start, goals) };
    while !cancelled() {
        if let Progress::Finished(path) = search.advance(ground, slice) {
            return vana_navigation::smooth(ground, &path?, cancelled);
        }
    }
    None
}

struct Pending {
    geom: usize,
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Option<Vec<Vec3>>>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Pending {
    fn start(ground: Ground, start: Vec3, goals: Vec<Goal>, rejoin: bool) -> Option<Self> {
        let geom = ground.geometry_key();
        let (send, result) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("navigator".into())
            .spawn(move || {
                let _ = send.send(run_plan(&ground, start, goals, rejoin, &stop));
            })
            .ok()?;
        Some(Self { geom, cancel, result })
    }
}

#[derive(Default)]
pub struct Planner(Option<Pending>);

impl Planner {
    pub fn cancel(&mut self) {
        self.0 = None;
    }

    pub fn start(&mut self, ground: &Ground, start: Vec3, goals: Vec<Goal>, rejoin: bool) {
        self.0 = None;
        if goals.is_empty() {
            return;
        }
        self.0 = Pending::start(ground.clone(), start, goals, rejoin);
    }

    pub fn poll(&mut self, ground: &Ground) -> Option<Option<Vec<PathPoint>>> {
        let search = self.0.as_mut()?;
        if search.geom != ground.geometry_key() {
            self.0 = None;
            return Some(None);
        }
        match search.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.0 = None;
                Some(None)
            }
            Ok(path) => {
                self.0 = None;
                let Some(points) = path else { return Some(None) };
                let mut out = vec![PathPoint { x: 0.0, y: 0.0, z: 0.0, remaining: 0.0 }; points.len()];
                let mut remaining = 0.0_f32;
                for i in (0..points.len()).rev() {
                    let p = points[i];
                    if let Some(b) = points.get(i + 1) {
                        remaining += (b.x - p.x).hypot(b.z - p.z);
                    }
                    out[i] = PathPoint { x: p.x, y: p.y, z: p.z, remaining };
                }
                Some(Some(out))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuideMode {
    #[default]
    Both,
    Trail,
    Arrow,
}

impl GuideMode {
    pub fn next(self) -> Self {
        match self {
            Self::Both => Self::Trail,
            Self::Trail => Self::Arrow,
            Self::Arrow => Self::Both,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Both => "Trail + Arrow",
            Self::Trail => "Trail only",
            Self::Arrow => "Arrow only",
        }
    }
}

pub struct Guide {
    pub pin: Pin,
    pub zone: u16,
    pub zones: Vec<u16>,
    pub has_rides: bool,
    pub ride: Option<transit::Ride>,
    pub stop: Option<transit::Ride>,
    pub path: Option<Vec<PathPoint>>,
    pub index: usize,
    pub turns: Vec<Turn>,
    pub distance: Option<f32>,
    pub estimate: Option<estimate::Estimate>,
    pub status: String,
    pub blocked: HashSet<u16>,
    pub arrived: bool,
    rejoining: bool,
    retry_at: Option<Instant>,
    planner: Planner,
}

impl Guide {
    pub fn new(pin: Pin) -> Self {
        Self {
            pin,
            zone: 0,
            zones: Vec::new(),
            has_rides: false,
            ride: None,
            stop: None,
            path: None,
            index: 0,
            turns: Vec::new(),
            distance: None,
            estimate: None,
            status: "Planning route".into(),
            blocked: HashSet::new(),
            arrived: false,
            rejoining: false,
            retry_at: None,
            planner: Planner::default(),
        }
    }

    pub fn cancel(&mut self) {
        self.planner.cancel();
    }

    pub fn plan(
        &mut self,
        zone: u16,
        pos: Vec3,
        ground: Option<&Ground>,
        lines: &[ZoneLineInfo],
        sub_area: Option<u16>,
        key_items: &HashSet<u16>,
        home_points: &[transit::HomePoint],
        now: Instant,
    ) {
        self.planner.cancel();
        self.zone = zone;
        self.path = None;
        self.index = 0;
        self.turns.clear();
        self.distance = None;
        self.estimate = None;
        self.ride = None;
        self.stop = None;
        self.rejoining = false;
        self.retry_at = None;
        self.arrived = false;

        if transit::aboard(zone) && self.pin.zone != zone {
            self.zones.clear();
            self.status = "In transit".into();
            return;
        }

        let live_tags: Vec<&str> = lines.iter().map(|l| l.tag.as_str()).collect();
        if self.pin.landing == Some(zone) {
            self.pin.on_foot = true;
        }
        if matches!(self.pin.travel, TravelMode::Ship | TravelMode::Crystal)
            && !self.pin.on_foot
            && self.pin.zone != zone
        {
            match transit::plan(zone, pos, &self.pin, &live_tags, &self.blocked, key_items, home_points) {
                Ok(it) => {
                    self.ride = it.rides.get(&0).cloned();
                    self.has_rides = !it.rides.is_empty();
                    self.zones = it.zones;
                }
                Err(msg) => {
                    self.zones.clear();
                    self.has_rides = false;
                    self.status = msg.into();
                    self.retry_at = Some(now + Duration::from_secs(2));
                    return;
                }
            }
        } else {
            self.has_rides = false;
            self.zones = routes::zones(zone, self.pin.zone, &live_tags, &self.blocked).unwrap_or_default();
        }

        if !self.zones.is_empty() {
            self.stop = transit::stop(zone, pos, sub_area, self.pin.zone, self.ride.as_ref());
            if let Some(stop) = &self.stop
                && stop.aboard
            {
                self.status = transit::prompt(stop);
                return;
            }
        }

        let Some(ground) = ground else {
            self.status = "Waiting for ground".into();
            self.retry_at = Some(now + Duration::from_millis(500));
            return;
        };
        if ground.height(pos, 2.0).is_none() {
            self.status = "Waiting for ground".into();
            self.retry_at = Some(now + Duration::from_millis(500));
            return;
        }
        if self.zones.is_empty() {
            self.status = if self.blocked.is_empty() { "No known exit" } else { "No walkable exit found" }.into();
            self.retry_at = Some(now + Duration::from_secs(8));
            return;
        }

        let goals = if let Some(stop) = &self.stop {
            transit::approaches(ground, stop)
        } else if self.zones.len() > 1 {
            routes::exits(zone, self.zones[1], lines)
        } else if self.pin.has_coords {
            vec![Goal { centre: self.pin.vec3(), tolerance: 1.25 }]
        } else {
            self.status = "No coordinates for destination".into();
            return;
        };

        if goals.is_empty() {
            if self.zones.len() > 1 {
                self.blocked.insert(self.zones[1]);
                self.retry_at = Some(now + Duration::from_millis(100));
            }
            self.status = "No reachable approach".into();
            return;
        }

        self.status = "Finding path".into();
        self.planner.start(ground, pos, goals, false);
    }

    pub fn update(
        &mut self,
        zone: u16,
        pos: Vec3,
        ground: Option<&Ground>,
        lines: &[ZoneLineInfo],
        sub_area: Option<u16>,
        key_items: &HashSet<u16>,
        home_points: &[transit::HomePoint],
        foot_speed: f32,
        ride_speed: f32,
        now: Instant,
    ) {
        if self.zone != zone {
            self.blocked.clear();
            self.plan(zone, pos, ground, lines, sub_area, key_items, home_points, now);
            return;
        }

        if let Some(retry) = self.retry_at
            && now >= retry
        {
            self.plan(zone, pos, ground, lines, sub_area, key_items, home_points, now);
            return;
        }

        if let Some(stop) = &self.stop
            && let Some(g) = ground
            && transit::at_stop(g, pos, stop)
        {
            self.status = transit::prompt(stop);
        }

        let Some(g) = ground else { return };
        if let Some(result) = self.planner.poll(g) {
            match result {
                Some(new_path) => {
                    if self.rejoining {
                        self.rejoining = false;
                        // Splice rejoin prefix onto remaining route if available.
                        if let (Some(old), Some(last)) = (&self.path, new_path.last()) {
                            let join_idx = old
                                .iter()
                                .enumerate()
                                .min_by(|(_, a), (_, b)| {
                                    let da = (a.x - last.x).hypot(a.z - last.z);
                                    let db = (b.x - last.x).hypot(b.z - last.z);
                                    da.total_cmp(&db)
                                })
                                .map_or(0, |(i, _)| i);
                            let mut combined = new_path;
                            combined.extend_from_slice(&old[join_idx..]);
                            recompute_remaining(&mut combined);
                            self.path = Some(combined);
                        } else {
                            self.path = Some(new_path);
                        }
                    } else {
                        self.path = Some(new_path);
                    }
                    self.index = 0;
                    if let Some(p) = &self.path {
                        self.turns = routes::turns(p);
                        self.status = "Follow guide".into();
                    }
                }
                None => {
                    if self.rejoining {
                        self.rejoining = false;
                        self.plan(zone, pos, Some(g), lines, sub_area, key_items, home_points, now);
                    } else if self.zones.len() > 1 {
                        self.blocked.insert(self.zones[1]);
                        self.plan(zone, pos, Some(g), lines, sub_area, key_items, home_points, now);
                    } else {
                        self.path = None;
                        self.status = "No walkable path found".into();
                    }
                    return;
                }
            }
        }

        let Some(path) = &self.path else { return };
        if path.is_empty() {
            return;
        }

        // Advance along waypoints, jumping forward if the player reaches a later waypoint.
        if let Some(hit) = (self.index..path.len()).rev().find(|&i| (path[i].x - pos.x).hypot(path[i].z - pos.z) < 2.5)
        {
            self.index = (hit + 1).min(path.len() - 1);
        }

        let target = path[self.index];
        let seg_dist = (target.x - pos.x).hypot(target.z - pos.z);
        let total_dist = seg_dist + target.remaining;
        self.distance = Some(total_dist);

        if self.zones.len() == 1 && self.stop.is_none() && total_dist < 3.0 {
            self.arrived = true;
            self.status = "Arrived".into();
            return;
        }

        // If player strays > 7 yalms off the current waypoint and no search is running, rejoin.
        if !self.rejoining && seg_dist > 7.0 && self.index < path.len() {
            let mut rejoin_goals = Vec::new();
            for wp in path.iter().skip(self.index).take(12) {
                rejoin_goals.push(Goal { centre: wp.vec3(), tolerance: 1.5 });
            }
            if !rejoin_goals.is_empty() {
                self.rejoining = true;
                self.status = "Rejoining route".into();
                self.planner.start(g, pos, rejoin_goals, true);
            }
        }

        self.estimate = estimate::remaining(
            &self.zones,
            self.stop.is_some(),
            self.has_rides,
            total_dist,
            path.last().copied(),
            &self.pin,
            foot_speed,
            ride_speed,
        );
    }

    pub fn next_waypoint(&self) -> Option<Vec3> {
        let path = self.path.as_ref()?;
        path.get(self.index).or_else(|| path.last()).map(|p| p.vec3())
    }

    pub fn world_shapes(&self, pos: Vec3, eye: Vec3, ground: Option<&Ground>, mode: GuideMode) -> Vec<LineVertex> {
        let mut tris = Vec::new();
        let Some(path) = &self.path else { return tris };
        if self.arrived || path.is_empty() {
            return tris;
        }

        if mode != GuideMode::Arrow
            && let Some(g) = ground
        {
            emit_trail(pos, g, &path[self.index..], &mut tris);
        }
        if mode != GuideMode::Trail
            && let Some(goal) = self.next_waypoint()
        {
            emit_arrow(pos, goal, eye, &mut tris);
        }
        tris
    }
}

fn recompute_remaining(path: &mut [PathPoint]) {
    let mut rem = 0.0_f32;
    for i in (0..path.len()).rev() {
        if let Some(next) = path.get(i + 1) {
            rem += (next.x - path[i].x).hypot(next.z - path[i].z);
        }
        path[i].remaining = rem;
    }
}

fn emit_arrow(p: Vec3, goal: Vec3, eye: Vec3, out: &mut Vec<LineVertex>) {
    let dx = goal.x - p.x;
    let dz = goal.z - p.z;
    let len = dx.hypot(dz);
    if len < 0.001 {
        return;
    }
    let (dx, dz) = (dx / len, dz / len);
    let v = |f: f32, r: f32, h: f32| Vec3::new(p.x + dx * f - dz * r, p.y - 2.65 - h, p.z + dz * f + dx * r);
    let top = [v(1.06, 0.0, 0.0), v(-0.66, -0.64, 0.0), v(-0.22, 0.0, 0.19), v(-0.66, 0.64, 0.0)];
    let low = [v(1.06, 0.0, -0.16), v(-0.66, -0.64, -0.16), v(-0.22, 0.0, -0.16), v(-0.66, 0.64, -0.16)];

    let mut faces: Vec<(bool, f32, [Vec3; 3], [f32; 4])> = Vec::with_capacity(12);
    let mut surface = |a: Vec3, b: Vec3, c: Vec3, rgba: [u8; 4]| {
        let ab = b - a;
        let ac = c - a;
        let to_eye = eye - a;
        let facing = ab.cross(ac).dot(to_eye);
        let centre = (a + b + c) / 3.0;
        let d2 = eye.distance_squared(centre);
        let color = [rgba[0] as f32 / 255.0, rgba[1] as f32 / 255.0, rgba[2] as f32 / 255.0, rgba[3] as f32 / 255.0];
        faces.push((facing <= 0.0, d2, [a, b, c], color));
    };

    surface(top[0], top[2], top[1], [255, 242, 177, 255]);
    surface(top[0], top[3], top[2], [255, 179, 41, 255]);
    surface(low[0], low[1], low[2], [137, 68, 13, 255]);
    surface(low[0], low[2], low[3], [107, 46, 12, 255]);
    let shades = [[206, 114, 18, 255], [156, 76, 14, 255], [102, 44, 15, 255], [179, 85, 10, 255]];
    for i in 0..4 {
        let j = (i + 1) % 4;
        surface(top[i], top[j], low[j], shades[i]);
        surface(top[i], low[j], low[i], shades[i]);
    }
    faces.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.total_cmp(&a.1)));
    for (_, _, [a, b, c], color) in faces {
        out.push(LineVertex { pos: a.to_array(), color });
        out.push(LineVertex { pos: b.to_array(), color });
        out.push(LineVertex { pos: c.to_array(), color });
    }
}

fn emit_trail(p: Vec3, ground: &Ground, nodes: &[PathPoint], out: &mut Vec<LineVertex>) {
    let mut a = Vec3::new(p.x, p.y - 0.08, p.z);
    let mut left: Option<Vec3> = None;
    let mut right: Option<Vec3> = None;
    let mut n = 0usize;

    let edge = |q: Vec3, sign: f32, nx: f32, nz: f32| Vec3::new(q.x + sign * nx * 0.18, q.y, q.z + sign * nz * 0.18);

    for (i, b) in nodes.iter().enumerate() {
        let dx = b.x - a.x;
        let dz = b.z - a.z;
        let len = dx.hypot(dz);
        if len <= 0.01 {
            continue;
        }
        let (sx, sz) = (a.x, a.z);
        let steps = (len / 0.85).ceil().max(1.0) as usize;
        let (nx, nz) = (-dz / len, dx / len);
        let mut cur_left = left.unwrap_or_else(|| edge(a, -1.0, nx, nz));
        let mut cur_right = right.unwrap_or_else(|| edge(a, 1.0, nx, nz));

        for j in 1..=steps {
            let t = j as f32 / steps as f32;
            let x = sx + dx * t;
            let z = sz + dz * t;
            let Some(y) = ground.height(Vec3::new(x, a.y + 0.08, z), 1.25) else { return };
            let nextp = Vec3::new(x, y - 0.08, z);
            let (mut ox, mut oz) = (nx, nz);
            if j == steps
                && let Some(c) = nodes.get(i + 1)
            {
                let ux = c.x - b.x;
                let uz = c.z - b.z;
                let d = ux.hypot(uz);
                if d > 0.01 {
                    let dot = (dx * ux + dz * uz) / (len * d);
                    let denom = (1.0 + dot).max(0.8);
                    ox = (nx - uz / d) / denom;
                    oz = (nz + ux / d) / denom;
                }
            }
            let l = edge(nextp, -1.0, ox, oz);
            let r = edge(nextp, 1.0, ox, oz);
            let alpha = (231_i32 - (n as i32) * 2).max(92) as f32 / 255.0;
            let color = [76.0 / 255.0, 218.0 / 255.0, 247.0 / 255.0, alpha];
            out.push(LineVertex { pos: cur_left.to_array(), color });
            out.push(LineVertex { pos: cur_right.to_array(), color });
            out.push(LineVertex { pos: l.to_array(), color });
            out.push(LineVertex { pos: cur_right.to_array(), color });
            out.push(LineVertex { pos: r.to_array(), color });
            out.push(LineVertex { pos: l.to_array(), color });
            n += 2;
            a = nextp;
            cur_left = l;
            cur_right = r;
        }
        left = Some(cur_left);
        right = Some(cur_right);
    }
}
