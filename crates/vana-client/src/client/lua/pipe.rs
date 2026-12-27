//! Something through every running mod's filters of one kind, in load order (docs/lua-mods.md 4.3): a chat line, a
//! typed line, a battle message, a packet, a key. A filter may pause where it stands (the main thread's budget is
//! spent, or it wants the world back): its pipe goes on with it in a later slice, in the mods' frame at the latest, and
//! what came after it waits in line, so the order holds and the main thread never waits for a mod.

use super::vm::{Pending, Step, Vm};
use super::{Host, World};
use mlua::{Function, MultiValue, Value};
use std::collections::VecDeque;

/// One thing's side of a pipe: its filters and what they make of it.
pub(super) trait Item {
    /// Mod `vm`'s filter `k` and its arguments: none past its last, `Some(None)` to pass this one by.
    fn next(&mut self, vm: &Vm, k: usize) -> Option<Option<(Function, MultiValue)>>;
    /// What a filter gave back; false ends the pipe here.
    fn took(&mut self, vm: &Vm, r: MultiValue) -> bool;
    /// The player's input: actions may act from its filters.
    fn input(&self) -> bool {
        false
    }
}

/// Where a thing stands in the filters: the mod (found again by id after a pause: the list may change meanwhile), its
/// filter next to run, and the one paused.
#[derive(Default)]
pub(in crate::client) struct Pipe {
    at: usize,
    id: String,
    k: usize,
    paused: Option<Pending>,
}

fn lent<R>(vm: &Vm, w: Option<&World>, f: impl FnOnce(&Vm) -> R) -> R {
    let mut out = None;
    super::lend_opt(vm, w, |vm| out = Some(f(vm)));
    out.expect("lend_opt runs its function")
}

impl Pipe {
    /// Runs on until the thing has been through every filter, or this slice ends: true when it has.
    pub(super) fn run(&mut self, item: &mut impl Item, vms: &[Vm], w: Option<&World>) -> bool {
        loop {
            if let Some(p) = self.paused.take() {
                // A mod gone meanwhile took its filter with it.
                let Some(at) = vms.iter().position(|v| v.manifest.id == self.id) else {
                    self.k = 0;
                    continue;
                };
                self.at = at;
                let vm = &vms[at];
                match lent(vm, w, |vm| vm.filter_resume(p)) {
                    Step::Paused(p) => {
                        self.paused = Some(p);
                        return false;
                    }
                    Step::Done(r) => {
                        self.k += 1;
                        if let Some(r) = r
                            && !item.took(vm, r)
                        {
                            return true;
                        }
                    }
                }
                continue;
            }
            let Some(vm) = vms.get(self.at) else { return true };
            if vm.suspended.is_some() {
                (self.at, self.k) = (self.at + 1, 0);
                continue;
            }
            match item.next(vm, self.k) {
                None => (self.at, self.k) = (self.at + 1, 0),
                Some(None) => self.k += 1,
                Some(Some((f, args))) => {
                    // Another of its mod's filters is paused, or the slice is over: in a later one. A paused handler or
                    // calls queued behind it never hold a filter back (an action packet waited seconds behind them).
                    if vm.filter_held() || super::worker::deferring() {
                        return false;
                    }
                    self.id.clone_from(&vm.manifest.id);
                    let input = item.input();
                    match lent(vm, w, |vm| vm.filter_start(f, args, input)) {
                        Step::Paused(p) => {
                            self.paused = Some(p);
                            return false;
                        }
                        Step::Done(r) => {
                            self.k += 1;
                            if let Some(r) = r
                                && !item.took(vm, r)
                            {
                                return true;
                            }
                        }
                    }
                }
            }
        }
    }

    /// A pipe given up before its end: a paused filter lets its mod's other calls go on.
    pub(super) fn abandon(self, vms: &[Vm]) {
        if self.paused.is_some()
            && let Some(vm) = vms.iter().find(|v| v.manifest.id == self.id)
        {
            vm.st.borrow_mut().held = false;
        }
    }
}

/// Filter `k` of a mod's list.
fn nth(vm: &Vm, k: usize, pick: fn(&super::vm::ModState) -> &Vec<(u64, mlua::RegistryKey)>) -> Option<Function> {
    let st = vm.st.borrow();
    pick(&st).get(k).and_then(|(_, key)| vm.lua.registry_value(key).ok())
}

/// A chat line (filters.chat): its text and mode as the filters leave them, or blocked.
pub(in crate::client) struct ChatItem<'a> {
    pub text: &'a mut String,
    pub mode: &'a mut u16,
    pub blocked: &'a mut bool,
}

impl Item for ChatItem<'_> {
    fn next(&mut self, vm: &Vm, k: usize) -> Option<Option<(Function, MultiValue)>> {
        use super::super::combat::{BATTLE_MODE, NO_MODE, is_battle};
        let f = nth(vm, k, |s| &s.chat_filters)?;
        let mode = *self.mode;
        let game_mode = (mode != NO_MODE && mode != BATTLE_MODE).then_some(mode as u8);
        let args = (self.text.as_str(), game_mode, is_battle(mode));
        Some(mlua::IntoLuaMulti::into_lua_multi(args, &vm.lua).ok().map(|a| (f, a)))
    }

    fn took(&mut self, _: &Vm, r: MultiValue) -> bool {
        use super::super::combat::{BATTLE, is_battle};
        match r.front() {
            Some(Value::Boolean(false)) => {
                *self.blocked = true;
                false
            }
            Some(Value::String(t)) => {
                *self.text = t.to_string_lossy();
                if let Some(m) = r.get(1).and_then(|m| m.as_integer()) {
                    let mode = *self.mode;
                    *self.mode = if is_battle(mode) { BATTLE | (m as u16 & 0xff) } else { m as u16 & 0xff };
                }
                true
            }
            _ => true,
        }
    }
}

/// A typed line (filters.typed), before our command parser: as the filters leave it, or blocked.
struct TypedItem {
    line: String,
    blocked: bool,
}

impl Item for TypedItem {
    fn next(&mut self, vm: &Vm, k: usize) -> Option<Option<(Function, MultiValue)>> {
        let f = nth(vm, k, |s| &s.typed_filters)?;
        // The filter reads a typed letter as its letter; what it gives back is as typed again.
        let a = mlua::IntoLuaMulti::into_lua_multi(crate::dat::font::latin_text(&self.line), &vm.lua).ok();
        Some(a.map(|a| (f, a)))
    }

    fn took(&mut self, _: &Vm, r: MultiValue) -> bool {
        match r.front() {
            Some(Value::Boolean(false)) => {
                self.blocked = true;
                false
            }
            Some(Value::String(t)) => {
                self.line = crate::dat::font::typed_text(&t.to_string_lossy());
                true
            }
            _ => true,
        }
    }
}

/// A battle message (filters.battle): each filter sees the lines so far and may drop the message, replace its lines, or
/// set its names' colour codes.
struct BattleItem {
    m: super::BattleMsg,
    actor: Option<crate::dat::battle::Who>,
    target: Option<crate::dat::battle::Who>,
    lines: Vec<String>,
    verdict: super::Verdict,
    /// The table the running filter was given, read back for the colours.
    table: Option<mlua::Table>,
}

impl BattleItem {
    fn table(&self, lua: &mlua::Lua) -> mlua::Result<mlua::Table> {
        let m = &self.m;
        let t = lua.create_table()?;
        t.set("id", m.id)?;
        t.set("category", m.category)?;
        t.set("value", m.value)?;
        t.set("mode", m.mode)?;
        t.set("lines", lua.create_sequence_from(self.lines.iter().map(String::as_str))?)?;
        // Each side by id; its name, flags and colour where it is known.
        for (key, id, x) in [("actor", m.actor, &self.actor), ("target", m.target, &self.target)] {
            if id == 0 {
                continue;
            }
            let p = lua.create_table()?;
            p.set("id", id)?;
            if let Some(x) = x {
                p.set("name", x.name.as_str())?;
                p.set("pc", x.pc)?;
                p.set("named", x.named)?;
                p.set("colour", x.colour)?;
            }
            t.set(key, p)?;
        }
        Ok(t)
    }

    fn take(&mut self, r: MultiValue) -> mlua::Result<bool> {
        let t = self.table.take();
        if let Some(t) = &t {
            for (key, x) in [("actor", &mut self.actor), ("target", &mut self.target)] {
                if let (Some(x), Some(p)) = (x.as_mut(), t.get::<Option<mlua::Table>>(key)?) {
                    x.colour = p.get::<Option<u8>>("colour")?.unwrap_or(0);
                }
            }
        }
        match r.into_iter().next().unwrap_or(Value::Nil) {
            Value::Boolean(false) => {
                self.verdict = super::Verdict::Drop;
                return Ok(false);
            }
            Value::String(s) => self.lines = vec![s.to_string_lossy()],
            Value::Table(l) => self.lines = l.sequence_values::<String>().collect::<mlua::Result<_>>()?,
            _ => return Ok(true),
        }
        self.verdict = super::Verdict::Replace(self.lines.clone());
        Ok(true)
    }
}

impl Item for BattleItem {
    fn next(&mut self, vm: &Vm, k: usize) -> Option<Option<(Function, MultiValue)>> {
        let f = nth(vm, k, |s| &s.battle_filters)?;
        match self.table(&vm.lua) {
            Ok(t) => {
                self.table = Some(t.clone());
                Some(mlua::IntoLuaMulti::into_lua_multi(t, &vm.lua).ok().map(|a| (f, a)))
            }
            Err(e) => {
                vm.error(&e);
                Some(None)
            }
        }
    }

    fn took(&mut self, vm: &Vm, r: MultiValue) -> bool {
        self.take(r).unwrap_or_else(|e| {
            vm.error(&e);
            true
        })
    }
}

/// A packet through one direction's hooks: each sees the original and the current bytes, whether an earlier hook
/// blocked it, and whether it was injected.
struct PacketItem {
    id: u16,
    cur: Vec<u8>,
    original: Vec<u8>,
    injected: bool,
    blocked: bool,
    outgoing: bool,
}

impl Item for PacketItem {
    fn next(&mut self, vm: &Vm, k: usize) -> Option<Option<(Function, MultiValue)>> {
        let (want, f) = {
            let st = vm.st.borrow();
            let hooks = if self.outgoing { &st.hooks_out } else { &st.hooks_in };
            let h = hooks.get(k)?;
            (h.1, vm.lua.registry_value::<Function>(&h.2).ok())
        };
        // A hook may change the id: the later ones are matched against the packet as it is then.
        if want.is_some_and(|i| i != self.id) {
            return Some(None);
        }
        let p = (|| -> mlua::Result<mlua::Table> {
            let t = vm.lua.create_table()?;
            t.set("id", self.id)?;
            t.set("data", vm.lua.create_string(&self.cur)?)?;
            t.set("original", vm.lua.create_string(&self.original)?)?;
            t.set("injected", self.injected)?;
            t.set("blocked", self.blocked)?;
            t.set("outgoing", self.outgoing)?;
            Ok(t)
        })();
        Some(f.zip(p.ok()).and_then(|(f, p)| mlua::IntoLuaMulti::into_lua_multi(p, &vm.lua).ok().map(|a| (f, a))))
    }

    fn took(&mut self, vm: &Vm, r: MultiValue) -> bool {
        let write = vm.st.borrow().granted.iter().any(|g| g == "packets.write");
        match r.into_iter().next().unwrap_or(Value::Nil) {
            Value::Boolean(false) | Value::String(_) if !write => {
                vm.error(&mlua::Error::runtime("changing or blocking packets needs packets.write (/lua grant)"));
            }
            Value::Boolean(false) => self.blocked = true,
            Value::String(s) => {
                let b = s.as_bytes().to_vec();
                if b.len() > 508 {
                    vm.error(&mlua::Error::runtime(format!(
                        "a packet is at most 508 bytes ({} returned): kept as it was",
                        b.len()
                    )));
                } else if b.len() >= 4 {
                    self.cur = super::fit(b);
                    self.id = super::packet_id(&self.cur);
                }
            }
            _ => {}
        }
        true
    }
}

/// A batch of packets one way: the ones still to go through, and the ones through.
struct Batch {
    sess: u32,
    outgoing: bool,
    todo: VecDeque<(u16, Vec<u8>, bool)>,
    on: Option<(Pipe, PacketItem, u16)>,
    out: Vec<(u16, Vec<u8>)>,
}

impl Batch {
    fn new(sess: u32, outgoing: bool, todo: VecDeque<(u16, Vec<u8>, bool)>) -> Self {
        Self { sess, outgoing, todo, on: None, out: Vec::new() }
    }

    /// On through the hooks: true when the whole batch is through.
    fn run(&mut self, vms: &[Vm], w: &World) -> bool {
        loop {
            if self.on.is_none() {
                let Some((sync, data, injected)) = self.todo.pop_front() else { return true };
                w.net.stats.keep_last(self.outgoing, &data);
                let item = PacketItem {
                    id: super::packet_id(&data),
                    original: data.clone(),
                    cur: data,
                    injected,
                    blocked: false,
                    outgoing: self.outgoing,
                };
                self.on = Some((Pipe::default(), item, sync));
            }
            let Some((pipe, item, _)) = self.on.as_mut() else { continue };
            if !pipe.run(item, vms, Some(w)) {
                return false;
            }
            let Some((_, item, sync)) = self.on.take() else { continue };
            if !item.blocked {
                self.out.push((sync, item.cur));
            }
        }
    }

    fn send(self, w: &World) {
        use super::super::net::NetCommand;
        if self.outgoing && self.out.iter().any(|p| p.0 == 0x01A || super::packet_id(&p.1) == 0x01A) {
            log::info!("TMP out 0x01A left the pipe");
        }
        let cmd = if self.outgoing {
            NetCommand::SendBatch(self.sess, self.out.into_iter().map(|p| p.1).collect())
        } else {
            NetCommand::Decode(
                self.sess,
                self.out
                    .into_iter()
                    .map(|(sync, data)| crate::net::map::session::SubPacket { id: super::packet_id(&data), sync, data })
                    .collect(),
            )
        };
        let _ = w.net.commands.send(cmd);
    }
}

/// What waits for the mods' filters, each kind in order.
#[derive(Default)]
pub(in crate::client) struct Queues {
    battle: VecDeque<(Pipe, BattleItem, super::super::combat::Tail)>,
    typed: VecDeque<(Pipe, TypedItem, super::super::textcmd::Mode)>,
    /// In, then out.
    packets: [VecDeque<Batch>; 2],
}

impl Queues {
    pub(super) fn is_empty(&self) -> bool {
        self.battle.is_empty() && self.typed.is_empty() && self.packets.iter().all(VecDeque::is_empty)
    }

    /// Everything given up (the mods stop): paused filters let go, and what waited goes on unfiltered where it can.
    pub(super) fn drain(&mut self, vms: &[Vm], w: &World) {
        for (p, ..) in self.battle.drain(..) {
            p.abandon(vms);
        }
        for (p, ..) in self.typed.drain(..) {
            p.abandon(vms);
        }
        for q in &mut self.packets {
            for mut b in q.drain(..) {
                if let Some((p, item, sync)) = b.on.take() {
                    p.abandon(vms);
                    b.out.push((sync, item.cur));
                }
                b.out.extend(b.todo.drain(..).map(|(s, d, _)| (s, d)));
                b.send(w);
            }
        }
    }
}

/// Every queue on as far as this slice goes: the chat lines, battle messages, typed lines, packets and input waiting
/// for the mods' filters. On the main thread under its budget, in the mods' frame until the main thread wants the
/// world back.
pub(in crate::client) fn flush(w: &mut World) {
    if w.chat.pending_len() == 0 && w.lua.queues.is_empty() && w.lua.input_q.is_empty() {
        return;
    }
    let mut host = Host::park(&mut w.lua);
    flush_chat(w, &host.vms);
    let mut tails = Vec::new();
    while let Some((pipe, item, _)) = host.queues.battle.front_mut() {
        if !pipe.run(item, &host.vms, Some(w)) {
            break;
        }
        let Some((_, item, tail)) = host.queues.battle.pop_front() else { break };
        tails.push((item, tail));
    }
    let mut lines = Vec::new();
    while let Some((pipe, item, _)) = host.queues.typed.front_mut() {
        if !pipe.run(item, &host.vms, Some(w)) {
            break;
        }
        let Some((_, item, mode)) = host.queues.typed.pop_front() else { break };
        if !item.blocked {
            lines.push((item.line, mode));
        }
    }
    for q in &mut host.queues.packets {
        while let Some(b) = q.front_mut() {
            if !b.run(&host.vms, w) {
                break;
            }
            if let Some(b) = q.pop_front() {
                b.send(w);
            }
        }
    }
    let input = super::input::flush_input(&mut host, w);
    w.lua = host;
    for (item, tail) in tails {
        super::super::combat::print_tail(w, tail, item.verdict, item.actor, item.target);
    }
    for (line, mode) in lines {
        super::super::textcmd::run_unfiltered(w, &line, mode);
    }
    super::input::finish_input(w, input);
    // Lines those printed go through too, when the slice allows.
    flush_chat_parked(w);
}

/// The mods stop (logout): what waits for their filters goes on unfiltered where it can (lines, packets, the held
/// input), the rest is dropped.
pub(in crate::client) fn give_up(w: &mut World) {
    let host = Host::park(&mut w.lua);
    for mut h in w.chat.take_pending() {
        std::mem::take(h.parts().0).abandon(&host.vms);
        w.chat.commit(h);
    }
    let mut host = host;
    let mut queues = std::mem::take(&mut host.queues);
    queues.drain(&host.vms, w);
    for h in std::mem::take(&mut host.input_q) {
        h.abandon(&host.vms);
        host.input_ready.push_back(false);
    }
    w.lua = host;
}

fn flush_chat_parked(w: &mut World) {
    if w.chat.pending_len() == 0 {
        return;
    }
    let host = Host::park(&mut w.lua);
    flush_chat(w, &host.vms);
    w.lua = host;
}

/// The chat lines waiting for the filters, into the log in order as each is through.
fn flush_chat(w: &mut World, vms: &[Vm]) {
    let mut q = w.chat.take_pending();
    for h in through_chat(&mut q, vms, Some(&*w)) {
        w.chat.commit(h);
    }
    w.chat.put_back(q);
}

type Held = super::super::combat::Held;

/// The lines from the front of `q` through the filters, as far as the slice goes.
fn through_chat(q: &mut VecDeque<Held>, vms: &[Vm], w: Option<&World>) -> Vec<Held> {
    let mut done = Vec::new();
    while let Some(h) = q.front_mut() {
        let (pipe, mut item) = h.parts();
        if !pipe.run(&mut item, vms, w) {
            break;
        }
        done.extend(q.pop_front());
    }
    done
}

/// A battle message's filters: the verdict now when they are through at once (and nothing waits before it), else none
/// and the rest of its printing (`tail`) runs when they are.
pub(in crate::client) fn battle(
    w: &mut World,
    m: super::BattleMsg,
    actor: &mut Option<crate::dat::battle::Who>,
    target: &mut Option<crate::dat::battle::Who>,
    lines: Vec<String>,
    tail: impl FnOnce() -> super::super::combat::Tail,
) -> Option<super::Verdict> {
    let mut item =
        BattleItem { m, actor: actor.take(), target: target.take(), lines, verdict: super::Verdict::Keep, table: None };
    let mut pipe = Pipe::default();
    if w.lua.queues.battle.is_empty() {
        let host = Host::park(&mut w.lua);
        let done = pipe.run(&mut item, &host.vms, Some(&*w));
        w.lua = host;
        if done {
            (*actor, *target) = (item.actor, item.target);
            return Some(item.verdict);
        }
    }
    w.lua.queues.battle.push_back((pipe, item, tail()));
    None
}

/// A typed line's filters: the line now when they are through at once (and nothing waits before it), else none and it
/// runs when they are.
pub(in crate::client) fn typed(w: &mut World, line: &str, mode: super::super::textcmd::Mode) -> Option<String> {
    if w.lua.queues.typed.is_empty() && w.lua.vms.iter().all(|v| v.st.borrow().typed_filters.is_empty()) {
        return Some(line.to_string());
    }
    let mut item = TypedItem { line: line.to_string(), blocked: false };
    let mut pipe = Pipe::default();
    if w.lua.queues.typed.is_empty() {
        let host = Host::park(&mut w.lua);
        let done = pipe.run(&mut item, &host.vms, Some(&*w));
        w.lua = host;
        if done {
            return (!item.blocked).then_some(item.line);
        }
    }
    w.lua.queues.typed.push_back((pipe, item, mode));
    None
}

/// A batch through one direction's hooks with what the mods injected, sent on (to be decoded, or to the server) as soon
/// as it is through.
pub(in crate::client) fn packets(w: &mut World, sess: u32, data: Vec<(u16, Vec<u8>)>, outgoing: bool) {
    let way = outgoing as usize;
    let injected: Vec<Vec<u8>> = w
        .lua
        .vms
        .iter()
        .flat_map(|v| {
            let mut st = v.st.borrow_mut();
            std::mem::take(if outgoing { &mut st.inject_out } else { &mut st.inject_in })
        })
        .collect();
    if sess == 0 && data.is_empty() && injected.is_empty() {
        return;
    }
    let todo = data.into_iter().map(|(s, d)| (s, d, false)).chain(injected.into_iter().map(|d| (0, d, true))).collect();
    let mut b = Batch::new(sess, outgoing, todo);
    if w.lua.queues.packets[way].is_empty() {
        let host = Host::park(&mut w.lua);
        let done = b.run(&host.vms, w);
        w.lua = host;
        if done {
            b.send(w);
            return;
        }
    }
    w.lua.queues.packets[way].push_back(b);
}

#[cfg(test)]
mod tests {
    use super::super::{manifest, vm, worker};
    use super::*;
    use std::path::PathBuf;

    fn vm(id: &str) -> Vm {
        let m = manifest::Manifest { id: id.into(), ..Default::default() };
        Vm::new(m, PathBuf::from("."), vm::Source::Dir(PathBuf::from("."))).unwrap()
    }

    /// A Lua function from `src` (a chunk returning it).
    fn func(vm: &Vm, src: &str) -> Function {
        vm.lua.load(src).eval().unwrap()
    }

    fn typed_filter(vm: &Vm, src: &str) {
        let k = vm.lua.create_registry_value(func(vm, src)).unwrap();
        vm.st.borrow_mut().typed_filters.push((1, k));
    }

    const SLOW: &str = "for i = 1, 3000000 do end";

    /// Past the main thread's budget a filter pauses and holds its mod; the pipe goes on with it later, in order, and
    /// the mod's other calls wait for it.
    #[test]
    fn slow_filter_pauses_and_goes_on() {
        let (a, b) = (vm("a"), vm("b"));
        typed_filter(&a, &format!("return function(l) {SLOW} return l .. ' a' end"));
        typed_filter(&b, "return function(l) return l .. ' b' end");
        let vms = [a, b];
        worker::main_here(false);
        let mut item = TypedItem { line: "x".into(), blocked: false };
        let mut pipe = Pipe::default();
        assert!(!pipe.run(&mut item, &vms, None), "paused in a's filter");
        assert!(vms[0].busy() && vms[0].st.borrow().held);
        // A call to the held mod waits behind its filter.
        vms[0].lua.load("calls = 0").exec().unwrap();
        vms[0].call(func(&vms[0], "return function() calls = calls + 1 end"), ());
        assert_eq!(vms[0].lua.load("return calls").eval::<i64>().unwrap(), 0);
        // The budget spent: nothing runs.
        worker::main_here(true);
        assert!(!pipe.run(&mut item, &vms, None));
        // The mods' frame (here: an unbudgeted thread) finishes it.
        worker::plain_here();
        assert!(pipe.run(&mut item, &vms, None));
        assert_eq!(item.line, "x a b");
        assert!(!vms[0].st.borrow().held);
        vms[0].catch_up();
        assert_eq!(vms[0].lua.load("return calls").eval::<i64>().unwrap(), 1);
        assert!(vms.iter().all(|v| v.st.borrow().errors.is_empty()));
    }

    /// A filter runs at once while its mod has a paused handler and calls queued behind it.
    #[test]
    fn filter_runs_past_a_paused_handler() {
        let a = vm("a");
        typed_filter(&a, "return function(l) return l .. ' a' end");
        a.lua.load("order = {}").exec().unwrap();
        worker::main_here(false);
        a.call(func(&a, &format!("return function() {SLOW} order[#order + 1] = 'long' end")), ());
        a.call(func(&a, "return function() order[#order + 1] = 'next' end"), ());
        assert!(a.st.borrow().paused.is_some() && a.busy());
        worker::plain_here();
        let vms = [a];
        let mut item = TypedItem { line: "x".into(), blocked: false };
        assert!(Pipe::default().run(&mut item, &vms, None));
        assert_eq!(item.line, "x a");
        vms[0].catch_up();
        assert_eq!(vms[0].lua.load("return table.concat(order, ',')").eval::<String>().unwrap(), "long,next");
    }

    /// A blocking filter ends the pipe; the ones after it never run.
    #[test]
    fn blocked_line_stops() {
        let (a, b) = (vm("a"), vm("b"));
        typed_filter(&a, "return function(l) return false end");
        typed_filter(&b, "return function(l) error('ran') end");
        let vms = [a, b];
        let mut item = TypedItem { line: "x".into(), blocked: false };
        assert!(Pipe::default().run(&mut item, &vms, None));
        assert!(item.blocked);
        assert!(vms[1].st.borrow().errors.is_empty());
    }

    /// Chat lines wait for the filters in order, keep their handles (serials) and marks, and a blocked one leaves no line.
    #[test]
    fn chat_lines_wait_in_order() {
        let a = vm("a");
        let k = vm_filter(
            &a,
            &format!("return function(t) if t == 'drop' then return false end {SLOW} return t .. '!' end"),
        );
        a.st.borrow_mut().chat_filters.push((1, k));
        let vms = [a];
        let mut chat = super::super::super::combat::ChatLog::default();
        chat.filtered = true;
        let first = chat.next_serial();
        chat.push("one");
        chat.mark_last(2);
        chat.push("drop");
        chat.push("three");
        assert_eq!(chat.len(), 0);
        chat.set_line(first, "uno".into());
        worker::main_here(false);
        let mut q = chat.take_pending();
        for h in through_chat(&mut q, &vms, None) {
            chat.commit(h);
        }
        assert_eq!(chat.len(), 0, "paused in the first line's filter");
        worker::plain_here();
        for h in through_chat(&mut q, &vms, None) {
            chat.commit(h);
        }
        chat.put_back(q);
        let texts: Vec<&str> = chat.lines().iter().map(|l| l.0.as_str()).collect();
        assert_eq!(texts, ["uno!", "three!"]);
        assert_eq!(chat.mark(0), 2);
        assert_eq!(chat.pending_len(), 0);
    }

    fn vm_filter(vm: &Vm, src: &str) -> mlua::RegistryKey {
        vm.lua.create_registry_value(func(vm, src)).unwrap()
    }

    /// A wait_until test past the budget pauses in its sleeper and passes later; a handler past it pauses and its
    /// mod's later calls queue behind it.
    #[test]
    fn main_budget_pauses_handlers_and_tests() {
        let a = vm("a");
        a.lua.load("order = {}").exec().unwrap();
        worker::main_here(false);
        a.call(func(&a, &format!("return function() {SLOW} order[#order + 1] = 'long' end")), ());
        assert!(a.st.borrow().paused.is_some());
        a.call(func(&a, "return function() order[#order + 1] = 'next' end"), ());
        assert_eq!(a.st.borrow().queued.len(), 1);
        worker::plain_here();
        a.catch_up();
        assert_eq!(a.lua.load("return table.concat(order, ',')").eval::<String>().unwrap(), "long,next");
        // wait_until with a slow test.
        a.call(
            func(
                &a,
                &format!(
                    "return function() wait_until(function() {SLOW} return true end) order[#order + 1] = 'woke' end"
                ),
            ),
            (),
        );
        a.st.borrow_mut().frame_no += 1;
        worker::main_here(false);
        a.wake();
        assert!(matches!(a.st.borrow().sleepers.first().map(|s| &s.wake), Some(vm::Wake::Until(_, _, Some(_)))));
        worker::plain_here();
        a.wake();
        assert_eq!(a.lua.load("return order[#order]").eval::<String>().unwrap(), "woke");
        assert!(a.st.borrow().errors.is_empty());
    }
}
