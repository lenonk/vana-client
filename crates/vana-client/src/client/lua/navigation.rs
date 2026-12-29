//! Per-mod navigation adapter. Keep one cancellable worker per mod. Share the terrain and snapshot doors.
use super::api;
use crate::client::ground::Ground;
use glam::Vec3;
use mlua::{Lua, Table};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;
use vana_navigation::{Goal, Progress, Search, Terrain};

impl Terrain for Ground {
    fn height(&self, p: Vec3, step: f32) -> Option<f32> {
        self.settle(p.x, p.z, p.y).filter(|y| (y - p.y).abs() <= step)
    }
    fn traverse(&self, from: Vec3, to: Vec3) -> Option<Vec3> {
        if from.distance_squared(to) > 64. {
            return None;
        }
        let got = self.walk(from, to, 1.2);
        // A sweep can finish partway through a stair step. Only allow the
        // extra vertical margin if the feet actually reached the requested
        // horizontal position. Continue from the simulated height.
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

fn plan(ground: &Ground, start: Vec3, goals: Vec<Goal>, rejoin: bool, stop: &AtomicBool) -> Option<Vec<Vec3>> {
    let cancelled = || stop.load(Ordering::Relaxed);
    let slice = Duration::from_millis(2);
    // Long legs can expand thousands of cells. Spend the full movement simulation on the
    // winning route first. Keep exact search for short legs and difficult terrain.
    if !rejoin && goals.iter().all(|g| start.distance(g.centre) >= 80.) {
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

fn point(t: &Table) -> mlua::Result<Vec3> {
    let p = Vec3::new(t.get("x")?, t.get("y")?, t.get("z")?);
    if p.is_finite() && p.abs().max_element() < 32768. { Ok(p) } else { Err(mlua::Error::runtime("Invalid waypoint")) }
}

#[derive(Default)]
pub(super) struct Planner(Option<Pending>);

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
    fn start(ground: Ground, start: Vec3, goals: Vec<Goal>, rejoin: bool) -> mlua::Result<Self> {
        let geom = ground.geometry_key();
        let (send, result) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("navigator".into())
            .spawn(move || {
                let _ = send.send(plan(&ground, start, goals, rejoin, &stop));
            })
            .map_err(mlua::Error::external)?;
        Ok(Self { geom, cancel, result })
    }
}

impl Planner {
    pub(super) fn step(
        &mut self,
        lua: &Lua,
        ground: &Ground,
        start: Option<Table>,
        goals: Option<Table>,
        rejoin: bool,
    ) -> mlua::Result<(bool, Option<Table>)> {
        let geom = ground.geometry_key();
        if let Some(start) = start {
            self.0 = None;
            let mut targets = Vec::new();
            if let Some(goals) = goals {
                for table in goals.sequence_values::<Table>().take(64) {
                    let t = table?;
                    targets.push(Goal {
                        centre: point(&t)?,
                        tolerance: t.get::<Option<f32>>("tolerance")?.unwrap_or(1.25),
                    });
                }
            }
            if targets.is_empty() {
                return Ok((true, None));
            }
            self.0 = Some(Pending::start(ground.clone(), point(&start)?, targets, rejoin)?);
        }
        let Some(search) = self.0.as_mut() else { return Ok((true, None)) };
        if search.geom != geom {
            self.0 = None;
            return Ok((true, None));
        }
        match search.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => Ok((false, None)),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.0 = None;
                Ok((true, None))
            }
            Ok(path) => {
                self.0 = None;
                let Some(points) = path else { return Ok((true, None)) };
                let out = lua.create_table()?;
                let mut remaining = 0.;
                for (i, p) in points.iter().enumerate().rev() {
                    if let Some(b) = points.get(i + 1) {
                        remaining += (b.x - p.x).hypot(b.z - p.z);
                    }
                    out.raw_set(
                        i + 1,
                        lua.create_table_from([("x", p.x), ("y", p.y), ("z", p.z), ("remaining", remaining)])?,
                    )?;
                }
                Ok((true, Some(out)))
            }
        }
    }
}

pub(super) fn install(lua: &Lua) -> mlua::Result<()> {
    let nav = lua.create_table()?;
    nav.set(
        "travel_speeds",
        lua.create_function(|lua, ()| {
            let w = api::world(lua)?;
            // The server supplies Speed before the client's mounted multiplier.
            let speed = w.my_motion.speed;
            Ok((super::super::run_speed(speed, 0), super::super::run_speed(speed, 5)))
        })?,
    )?;
    let planner = std::rc::Rc::new(std::cell::RefCell::new(Planner::default()));
    let cancel = planner.clone();
    nav.set(
        "cancel",
        lua.create_function(move |_, ()| {
            cancel.borrow_mut().0 = None;
            Ok(())
        })?,
    )?;
    nav.set(
        "step",
        lua.create_function_mut(move |lua, (start, goals, rejoin): (Option<Table>, Option<Table>, Option<bool>)| {
            let mut p = planner.borrow_mut();
            let Some(g) = api::world(lua)?.ground.as_ref() else {
                p.0 = None;
                return Ok((true, None));
            };
            p.step(lua, g, start, goals, rejoin.unwrap_or(false))
        })?,
    )?;
    nav.set(
        "sub_area",
        lua.create_function(|lua, ()| {
            let w = api::world(lua)?;
            if !w.in_scene() {
                return Ok(None);
            }
            Ok(w.sub.loading.map(|(id, _)| id).or(w.sub.current))
        })?,
    )?;
    nav.set(
        "reaches",
        lua.create_function(|lua, (a, b): (Table, Table)| {
            let (a, b) = (point(&a)?, point(&b)?);
            Ok(api::world(lua)?.ground.as_ref().is_some_and(|g| g.traverse(a, b).is_some()))
        })?,
    )?;
    lua.globals().set("nav", nav)
}
