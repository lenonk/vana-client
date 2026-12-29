//! Incremental route planning for a loaded zone. The client owns collision and movement.
use glam::Vec3;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};
use std::time::{Duration, Instant};

pub trait Terrain {
    fn height(&self, p: Vec3, step: f32) -> Option<f32>;
    fn traverse(&self, from: Vec3, to: Vec3) -> Option<Vec3>;
}

#[derive(Clone, Copy)]
pub struct Goal {
    pub centre: Vec3,
    pub tolerance: f32,
}

#[derive(Clone, Copy)]
struct Node {
    p: Vec3,
    cost: f32,
    parent: Option<usize>,
}

struct Edge(Node, f32);
impl PartialEq for Edge {
    fn eq(&self, other: &Self) -> bool {
        self.1 == other.1
    }
}
impl Eq for Edge {}
impl PartialOrd for Edge {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Edge {
    fn cmp(&self, other: &Self) -> Ordering {
        other.1.total_cmp(&self.1)
    }
}

pub struct Search {
    start: Vec3,
    goals: Vec<Goal>,
    open: BinaryHeap<Edge>,
    closed: HashSet<(i32, i32, i32)>,
    nodes: Vec<Node>,
    total_nodes: usize,
    step: f32,
    rejoining: bool,
    best: Option<(f32, usize, Vec3)>,
}

pub enum Progress {
    Searching,
    Finished(Option<Vec<Vec3>>),
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    (a.x - b.x).hypot(a.z - b.z)
}

impl Search {
    pub fn new(start: Vec3, goals: Vec<Goal>) -> Self {
        let near = goals.iter().any(|g| distance(g.centre, start) < 80.);
        let mut search = Self {
            start,
            goals,
            open: BinaryHeap::new(),
            closed: HashSet::new(),
            nodes: Vec::new(),
            total_nodes: 0,
            rejoining: false,
            best: None,
            step: if near { 2.0 } else { 3. },
        };
        search.seed();
        search
    }

    /// For a connector, the goal is the least walking distance back to the leg.
    /// Use the unweighted lower bound and include the final sweep in the cost.
    pub fn rejoin(start: Vec3, goals: Vec<Goal>) -> Self {
        let mut search = Self::new(start, goals);
        search.rejoining = true;
        search.step = 2.;
        search
    }

    fn finish(&self, index: usize, at: Vec3) -> Progress {
        let mut path = vec![at];
        let mut prev = Some(index);
        while let Some(i) = prev {
            path.push(self.nodes[i].p);
            prev = self.nodes[i].parent;
        }
        path.reverse();
        Progress::Finished(Some(path))
    }

    fn seed(&mut self) {
        self.open.clear();
        self.nodes.clear();
        self.closed.clear();
        self.open.push(Edge(Node { p: self.start, cost: 0., parent: None }, 0.));
    }

    fn key(&self, p: Vec3) -> (i32, i32, i32) {
        (
            ((p.x - self.start.x) / self.step).round() as i32,
            (p.y / 1.5).round() as i32,
            ((p.z - self.start.z) / self.step).round() as i32,
        )
    }

    fn enqueue(&mut self, p: Vec3, parent: usize) {
        let h = self.goals.iter().map(|g| distance(p, g.centre)).fold(f32::INFINITY, f32::min);
        let cost = self.nodes[parent].cost + distance(self.nodes[parent].p, p);
        let estimate = cost + if self.rejoining { h } else { 1.65 * h };
        if self.best.is_none_or(|best| estimate < best.0) {
            self.open.push(Edge(Node { p, cost, parent: Some(parent) }, estimate));
        }
    }

    /// Only sweep edges when they reach the front of the queue. A rejected approach leaves
    /// the cell available from another direction. Keep floors separate at bridges and tunnels.
    pub fn advance(&mut self, ground: &impl Terrain, budget: Duration) -> Progress {
        let deadline = Instant::now() + budget;
        loop {
            let limit = self.nodes.len() >= 48_000 || self.total_nodes >= 48_000 || self.open.len() > 96_000;
            if let Some((cost, index, at)) = self.best
                && (limit || self.open.peek().is_none_or(|edge| edge.1 >= cost))
            {
                return self.finish(index, at);
            }
            if limit || self.open.is_empty() {
                // A short route can miss a staircase entirely on the two-yalm
                // grid. Retry small exhausted components with the same finer
                // search used on long legs. Keep the full search cap and
                // off-route connector costs unchanged.
                if !limit
                    && self.total_nodes < 48_000
                    && self.nodes.len() <= 4096
                    && (self.step > 2. || (self.step == 2. && !self.rejoining))
                {
                    self.step = 1.5;
                    self.seed();
                } else {
                    return Progress::Finished(None);
                }
            }
            if Instant::now() >= deadline {
                return Progress::Searching;
            }
            let Edge(mut node, _) = self.open.pop().unwrap();
            if self.closed.contains(&self.key(node.p)) {
                continue;
            }
            if let Some(i) = node.parent {
                let from = self.nodes[i].p;
                let Some(at) = ground.traverse(from, node.p) else {
                    // A stair can be walkable end-to-end even when our feet won't
                    // settle on the riser. On the fine pass only, queue the far
                    // landing for a full collision sweep, never a jump.
                    let len = distance(from, node.p);
                    if self.step == 1.5 && len < 2.2 {
                        let mut landing = from + (node.p - from) * if len < 2. { 4. } else { 3. };
                        landing.y = from.y;
                        if let Some(y) = ground.height(landing, 2.) {
                            landing.y = y;
                            if !self.closed.contains(&self.key(landing)) {
                                self.enqueue(landing, i);
                            }
                        }
                    }
                    continue;
                };
                node.p = at;
            }
            if !self.closed.insert(self.key(node.p)) {
                continue;
            }
            let p = node.p;
            let index = self.nodes.len();
            self.nodes.push(node);
            self.total_nodes += 1;
            for g in &self.goals {
                let gap = distance(p, g.centre);
                let cost = node.cost + gap;
                if gap > self.step * 1.6 || self.best.is_some_and(|best| cost >= best.0) {
                    continue;
                }
                let mut end = g.centre;
                let Some(height) = ground.height(end.with_y(p.y), self.step * 1.6) else { continue };
                end.y = height;
                if (height - g.centre.y).abs() > g.tolerance {
                    continue;
                }
                if let Some(at) = ground.traverse(p, end)
                    && (at.y - g.centre.y).abs() <= g.tolerance
                {
                    if !self.rejoining {
                        return self.finish(index, at);
                    }
                    self.best = Some((cost, index, at));
                }
            }
            for i in -1..=1 {
                for j in -1..=1 {
                    if i == 0 && j == 0 {
                        continue;
                    }
                    let mut next = p + Vec3::new(i as f32, 0., j as f32) * self.step;
                    let len = distance(p, next);
                    let Some(y) = ground.height(next, len) else { continue };
                    next.y = y;
                    if self.closed.contains(&self.key(next)) {
                        continue;
                    }
                    self.enqueue(next, index);
                }
            }
        }
    }
}

/// Check a proposed path using the actual movement rules. If a corner is too tight,
/// try a single waypoint on either side, rejoining within two steps. Never return a
/// partial route. The caller can retry with exact collision throughout the search.
pub fn validate(ground: &impl Terrain, path: &[Vec3], cancelled: impl Fn() -> bool) -> Option<Vec<Vec3>> {
    let mut here = *path.first()?;
    let mut checked = vec![here];
    let mut i = 1;
    while i < path.len() {
        if cancelled() {
            return None;
        }
        if let Some(at) = ground.traverse(here, path[i]) {
            checked.push(at);
            here = at;
            i += 1;
            continue;
        }
        let (used, mid, at) = path[i..].iter().take(2).enumerate().find_map(|(skip, &end)| {
            let side = Vec3::new(here.z - end.z, 0., end.x - here.x).normalize_or_zero();
            // Half a yalm clears the player's collision radius. Check both legs of each detour.
            for offset in [0., 0.55, -0.55, 1.1, -1.1, 1.65, -1.65, 2.2, -2.2] {
                let mut p = here.lerp(end, 0.5) + side * offset;
                let Some(y) = ground.height(p, 1.25) else { continue };
                p.y = y;
                if here.distance(p) > 6. || p.distance(end) > 6. {
                    continue;
                }
                if let Some(mid) = ground.traverse(here, p)
                    && let Some(at) = ground.traverse(mid, end)
                {
                    return Some((skip + 1, mid, at));
                }
            }
            None
        })?;
        checked.extend([mid, at]);
        here = at;
        i += used;
    }
    smooth(ground, &checked, cancelled)
}

/// Pull a checked grid path taut once, off the render thread. Keep short samples for
/// reconnecting and height changes. An obstructed chord never replaces a checked bend.
pub fn smooth(ground: &impl Terrain, path: &[Vec3], cancelled: impl Fn() -> bool) -> Option<Vec<Vec3>> {
    let mut result = vec![*path.first()?];
    let mut i = 0;
    while i + 1 < path.len() {
        if cancelled() {
            return None;
        }
        let from = path[i];
        // Bound the work on winding paths. Probe the widest chord first, preserving
        // the original segment if nothing can be skipped.
        let mut next = i + 1;
        'chord: for j in (i + 2..=usize::min(i + 16, path.len() - 1)).rev() {
            let to = path[j];
            let steps = (distance(from, to) / 3.75).ceil().max(1.) as usize;
            if steps > 24 {
                continue;
            }
            let mut samples = Vec::with_capacity(steps);
            let mut at = from;
            for n in 1..=steps {
                if cancelled() {
                    return None;
                }
                let mut p = to;
                if n < steps {
                    p = from.lerp(to, n as f32 / steps as f32);
                    p.y = at.y;
                    let Some(y) = ground.height(p, 3.75) else { continue 'chord };
                    p.y = y;
                }
                let Some(hit) = ground.traverse(at, p) else { continue 'chord };
                if hit.distance(p) >= 0.12 {
                    continue 'chord;
                }
                at = hit;
                samples.push(if n == steps { to } else { hit });
            }
            result.extend(samples);
            next = j;
            break;
        }
        if next == i + 1 {
            result.push(path[next]);
        }
        i = next;
    }
    Some(result)
}
