-- The set builder's engine: the whole item list indexed by slot (a slice a frame), our gear scanned, each set of the
-- job built for our level (one a frame), and the sets worn around actions as the other front ends wear theirs:
-- precast, the action, midcast; between actions the set for our status.
-- Sets are built only while the window is open (and once for a job that has none yet); otherwise the sets last built
-- are worn as they are, whatever is gained or lost meanwhile. Saved per character (storage.character.builder): what
-- the player chose by hand (a slot's piece, held through rebuilds), the toggles, and the built sets of each job.

local core = require("src.core")
local pick = require("src.build.pick")
local sets = require("src.build.sets")
local wslist = require("src.build.ws")
local blu = require("src.build.blu")

local M = {}

-- The game, through one table (tests replace it).
M.H = {
  player = function() return game.player() end,
  me = function()
    local p = game.player()
    return p and game.entity(p.id)
  end,
  items = function(bag) return game.items(bag) end,
  item = function(id) return res.item(id) end,
  spell = function(id) return res.spell(id) end,
  ability = function(id) return res.ability(id) end,
  job = function(id) return res.job(id) end,
  time = function() return game.time() end,
  weather = function() return game.weather() end,
  buffs = function() return game.buffs() end,
  -- Our pet is out.
  pet = function()
    local p = game.player()
    return p ~= nil and p.pet ~= nil
  end,
  storage = function() return storage.character end,
  -- Our superior level (0 before the server sent our stats).
  su = function()
    local s = game.stats and game.stats()
    return s and s.superior_level or 0
  end,
  cap_setting = function() return settings.get("cap") end,
  ws_line = function() return settings.get("ws_line") ~= false end,
  -- Gear Swapping and Set Builder on: the sets are built (worn only with the window's switch on too).
  on = function() return settings.get("on") ~= false and settings.get("builder") ~= false end,
}

-- Equipment item ids (armour and weapons).
M.RANGES = { { 0x2800, 0x3FFF }, { 0x4000, 0x59FF }, { 0x5A00, 0x6FFF } }
M.SLICE = 600
M.FIRST_SETTLE = 10

local state = {
  -- building: a rebuild is under way (the window opened, or a job with no sets stored); stops when it is done.
  building = false,
  index = {}, next_id = nil, range = 1, ready = false,
  job = nil, level = nil, su = 0, owned = nil, owned_sig = nil,
  at_cap = nil, at_level = nil, need_cands = false,
  -- built: the sets (stale ones kept through a rebuild); fresh: those built since the last rebuild began.
  built = {}, queue = {}, names = {}, fresh = {}, built_job = nil,
}
M.state = state

-- ---- The saved choices ----

local function saved()
  local st = M.H.storage()
  st.builder = st.builder or { jobs = {}, modes = {} }
  return st.builder
end

-- The hand picks of a job's set: {slot name = {name, augments}}.
function M.hand(job, set_name)
  local b = saved()
  b.jobs[job] = b.jobs[job] or {}
  b.jobs[job][set_name] = b.jobs[job][set_name] or {}
  return b.jobs[job][set_name]
end

function M.modes() return saved().modes end

-- The window is showing (window.lua sets this): sets are built only then.
M.is_open = function() return false end

-- The built sets of each job and the gear held when they were built, as plain data.
local function stored()
  local b = saved()
  b.stored = b.stored or {}
  b.stored.jobs = b.stored.jobs or {}
  return b.stored
end

local function pack(r)
  local slots = {}
  for slot, o in pairs(r.slots or {}) do
    if o.pick then
      local move = o.pick.s and o.pick.s.stats and o.pick.s.stats.move or 0
      slots[#slots + 1] = { slot = slot, id = o.pick.id, aug = o.pick.owned and o.pick.owned.augments or nil,
        move = move > 0 and move or nil }
    end
  end
  return { at = r.at, slots = slots }
end

-- A stored set in the shape pieces() and tick() read; `stored` marks it for the window (no scores in it).
local function unpack_set(t)
  local r = { at = t.at, stored = true, slots = {} }
  for _, s in ipairs(t.slots or {}) do
    r.slots[s.slot] = { pick = { id = s.id, owned = s.aug and { augments = s.aug } or nil,
      s = { stats = { move = s.move or 0 } } } }
  end
  return r
end

-- The sets the player turned off in the window, per job: never worn (the gear stays as it is).
function M.set_off(job, name)
  local off = saved().off
  return off ~= nil and off[job] ~= nil and off[job][name] == true
end
-- No re-wear here: tick wears the status set again once it is back on, and an unrelated set changes nothing.
function M.set_set_off(job, name, off)
  local b = saved()
  b.off = b.off or {}
  b.off[job] = b.off[job] or {}
  b.off[job][name] = off or nil
end

-- The player turned the builder's swapping on (the window's switch), per character.
function M.active() return saved().active == true end
function M.set_active(on) saved().active = on or nil end

-- ---- The level cap the references are for ----

function M.cap()
  local c = M.H.cap_setting()
  if c == "75" or c == 75 then return 75 end
  if c == "99" or c == 99 then return 99 end
  return (state.level or 1) > 75 and 99 or 75
end

-- ---- Our gear ----

local ALL_BAGS = { 0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16 }
local EQUIP = {}
for _, b in ipairs(core.EQUIP_BAGS) do EQUIP[b] = true end

-- Every piece in the equippable bags, and the others' too (to say where a piece is kept).
local function scan()
  local owned, elsewhere, sig = {}, {}, {}
  for _, bag in ipairs(ALL_BAGS) do
    for _, it in ipairs(M.H.items(bag) or {}) do
      local rec = it.id and it.id > 0 and pick.item(it.id)
      if rec and rec.slots and rec.slots ~= 0 then
        core.want_augments(it.extdata, it.id)
        local entry = { id = it.id, name = rec.name, key = bag .. ":" .. it.slot, bag = bag, index = it.slot,
          augments = it.extdata and core.augments[it.extdata] or nil }
        if EQUIP[bag] then owned[#owned + 1] = entry else elsewhere[#elsewhere + 1] = entry end
        -- The augments themselves, not whether they are decoded yet: an enchantment's timer changes the data when
        -- the item is put on, and must not rebuild every set.
        local aug = entry.augments and #entry.augments > 0 and ("a" .. table.concat(entry.augments, ";")) or ""
        sig[#sig + 1] = entry.key .. "=" .. it.id .. aug
      end
    end
  end
  return owned, elsewhere, table.concat(sig, ",")
end

-- ---- The sets of a job ----

-- The weapon types we hold weapons of (their weapon skills get sets).
local SKILL_NAME = { [1] = "hand_to_hand", [2] = "dagger", [3] = "sword", [4] = "great_sword", [5] = "axe",
  [6] = "great_axe", [7] = "scythe", [8] = "polearm", [9] = "katana", [10] = "great_katana", [11] = "club",
  [12] = "staff", [25] = "archery", [26] = "marksmanship", [27] = "throwing" }

function M.weapon_types()
  local out = {}
  for _, o in ipairs(state.owned or {}) do
    local rec = pick.item(o.id)
    if rec and rec.skill and SKILL_NAME[rec.skill] then out[SKILL_NAME[rec.skill]] = true end
  end
  return out
end

-- A set by name: a catalogue set, or "WS:<id>" from the weapon skill's facts.
function M.set_def(name)
  local id = name:match("^WS:(%d+)$")
  if id then
    id = tonumber(id)
    local ws = wslist[id]
    if not ws then return nil end
    local a = M.H.ability(id)
    return sets.ws_set(id, ws, a and a.name)
  end
  return sets.SETS[name]
end

-- The job's sets in the window's order: the catalogue's, then a set per weapon skill of the weapon types we hold.
function M.job_sets(job)
  local out = {}
  for _, s in ipairs(sets.JOBS[job] or {}) do out[#out + 1] = s end
  local types = M.weapon_types()
  for _, id in ipairs(sets.ws_ids(job, wslist)) do
    if types[wslist[id].skill] then out[#out + 1] = "WS:" .. id end
  end
  return out
end

local function ctx()
  local p = M.H.player() or {}
  local me = M.H.me() or {}
  local owns, kept = {}, {}
  for _, o in ipairs(state.owned or {}) do owns[o.id] = true end
  for _, e in ipairs(state.elsewhere or {}) do kept[e.id] = kept[e.id] or e.bag end
  return { job = state.job, job_id = p.main_job, race = me.race, level = state.level, su = state.su, cap = M.cap(),
    owned = state.owned or {}, owns = owns, kept = kept, at_cap = state.at_cap or {}, at_level = state.at_level or {},
    names = state.names,
    mage = sets.MAGE_JOBS[state.job], melee_sets = sets.MELEE_SETS, bis = nil }
end

-- Builds one set now (the window's selection may ask before the queue reaches it).
function M.build(name)
  local def = M.set_def(name)
  if not def or not state.ready or not state.at_cap then return nil end
  local c = ctx()
  local ok, bis = pcall(require, "src.build.bis")
  if ok and bis then c.bis = bis.lookup(M.cap(), state.job, name) end
  local r = pick.build(c, def, name)
  r.at = state.level
  state.built[name] = r
  if state.pending then state.pending.sets[name] = pack(r) end
  state.fresh = state.fresh or {}
  state.fresh[name] = true
  return r
end

-- ---- The frame: the index, the scan and the build queue ----

local function index_step()
  if state.ready then return end
  local r = M.RANGES[state.range]
  local from = state.next_id or r[1]
  local to = math.min(from + M.SLICE - 1, r[2])
  local ids = {}
  for id = from, to do ids[#ids + 1] = id end
  pick.index_add(state.index, ids)
  for _, id in ipairs(ids) do
    local rec = pick.item(id)
    if rec and rec.name and rec.name ~= "" and rec.slots and rec.slots ~= 0 then
      state.names[rec.name] = state.names[rec.name] or {}
      table.insert(state.names[rec.name], id)
    end
  end
  if to >= r[2] then
    state.range, state.next_id = state.range + 1, nil
    if state.range > #M.RANGES then state.ready = true end
  else
    state.next_id = to + 1
  end
end

-- Queues every set of the job again. The sets built stay in use until each is built again (a weapon skill right
-- after a loot still has its set); another job's are dropped.
function M.rebuild()
  state.queue, state.fresh = {}, {}
  if state.built_job ~= state.job then state.built, state.built_job = {}, state.job end
  if not state.job then return end
  state.building = true
  -- Stored when the whole rebuild is done: a logout half way keeps the sets stored before.
  state.pending = { job = state.job, level = state.level, su = state.su, sets = {} }
  for _, s in ipairs(M.job_sets(state.job)) do state.queue[#state.queue + 1] = s end
end

-- A job's stored sets, worn as they were built: false when it has none. The augmented pieces they name are decoded
-- now, so the first wear finds them.
local function load_job(job)
  local j = stored().jobs[job]
  if not j or not j.sets or next(j.sets) == nil then return false end
  state.built, state.built_job, state.fresh, state.queue = {}, job, {}, {}
  local want = {}
  for name, t in pairs(j.sets) do
    local r = unpack_set(t)
    state.built[name] = r
    for _, o in pairs(r.slots) do
      if o.pick.owned then want[o.pick.id] = true end
    end
  end
  state.job, state.level, state.su = job, j.level, j.su or 0
  state.owned, state.owned_sig = stored().owned or {}, nil
  if next(want) then
    for _, bag in ipairs(core.EQUIP_BAGS) do
      for _, it in ipairs(M.H.items(bag) or {}) do
        if want[it.id] then core.want_augments(it.extdata, it.id) end
      end
    end
  end
  return true
end

-- The window opened: the gear is read again and every set built again.
function M.opened()
  state.building, state.first = true, false
  state.owned_sig = nil
  M.refresh()
end

-- Puts a set first in the queue (the one the window shows, or an action wants).
function M.want_first(name)
  if not state.building or not name or (state.fresh and state.fresh[name]) then return end
  for i, s in ipairs(state.queue) do
    if s == name then table.remove(state.queue, i) break end
  end
  table.insert(state.queue, 1, name)
end

-- The job, the level, the superior level and the bags (a timer and item_change call it). A job change wears the new
-- job's stored sets; only while building (the window open, or a job with none stored) is the gear read and a change
-- rebuilds every set.
function M.refresh()
  if not M.H.on() then return end
  local p = M.H.player()
  if not p or not p.main_job or p.main_job == 0 then return end
  local job = M.H.job(p.main_job)
  if job ~= state.job and not M.is_open() and load_job(job) then
    state.building = false
    return
  end
  -- A job with no sets stored: built now, and again while the bags still change (at login they may not be in yet).
  if job ~= state.job then state.building, state.first = true, true end
  if not state.building then return end
  local owned, elsewhere, sig = scan()
  local kept = {}
  for _, o in ipairs(owned) do kept[#kept + 1] = { id = o.id, name = o.name } end
  stored().owned = kept
  local su = M.H.su() or 0
  state.elsewhere = elsewhere
  local changed = job ~= state.job or p.main_level ~= state.level or su ~= state.su
  if changed then state.need_cands = true end
  if changed or sig ~= state.owned_sig then
    state.job, state.level, state.su, state.owned, state.owned_sig = job, p.main_level, su, owned, sig
    M.rebuild()
  end
end

-- One step of the work: a slice of the index; once it is whole, the job's candidates (at the cap and at our level)
-- when the job or the level changed; then one set from the queue. Returns true while there is work left.
function M.step()
  if not M.H.on() or not (state.building or M.is_open()) then return false end
  if not state.ready then
    index_step()
    return true
  end
  if not state.job then return false end
  if state.need_cands or not state.at_cap then
    state.need_cands = false
    local p = M.H.player() or {}
    local me = M.H.me() or {}
    state.at_cap = pick.candidates(state.index, p.main_job, me.race, M.cap())
    state.at_level = pick.candidates(state.index, p.main_job, me.race, state.level, state.su)
    if state.built_job ~= state.job then state.built, state.built_job = {}, state.job end
    return true
  end
  if #state.queue > 0 then
    -- One set that fails to build must not end the worker (no set would be built again this session).
    local name = table.remove(state.queue, 1)
    local ok, err = pcall(M.build, name)
    if not ok then
      -- Tried until the next rebuild: queued again, it would fail the same way, and say so every tick.
      state.fresh = state.fresh or {}
      state.fresh[name] = true
      chat.add("Gearshift: the " .. tostring(name) .. " set could not be built: " .. tostring(err))
    end
    return true
  end
  -- The rebuild is done: stored (a set that failed keeps the one stored before), then kept as it is until the window
  -- opens again.
  local done = state.pending
  if done and done.job == state.job then
    state.pending = nil
    local before = stored().jobs[done.job]
    for name, t in pairs(before and before.sets or {}) do
      if done.sets[name] == nil and state.fresh[name] then done.sets[name] = t end
    end
    stored().jobs[done.job] = { level = done.level, su = done.su, sets = done.sets }
    if storage.save then storage.save() end
  end
  if state.building and not M.is_open() then
    -- A first build stays open to bag changes until the bags have been still for FIRST_SETTLE seconds.
    if state.first and done then state.settle = clock() + M.FIRST_SETTLE end
    if not state.first or clock() >= (state.settle or 0) then state.building, state.first = false, false end
  end
  return false
end
M.frame = M.step

-- The worker: steps the work in the background, yielding when its share of a frame is used.
local SHARE = 0.0015
function M.worker()
  local t0 = clock()
  pick.pace = function()
    if clock() - t0 > SHARE then
      sleep_frames(1)
      t0 = clock()
    end
  end
  while true do
    t0 = clock()
    local more = M.step()
    sleep_frames(more and 1 or 10)
  end
end

-- ---- Wearing sets ----

-- A set's pieces: the hand picks first, then the build's (a set not built yet is asked for first).
function M.pieces(name)
  local out = {}
  local r = state.built[name]
  if not (state.fresh and state.fresh[name]) then M.want_first(name) end
  if r then
    for slot, o in pairs(r.slots) do
      if o.pick then
        local rec = pick.item(o.pick.id)
        out[slot] = { name = rec and rec.name, augments = o.pick.owned and o.pick.owned.augments or nil }
      end
    end
  end
  for slot_name, h in pairs(M.hand(state.job, name)) do
    for slot, n in pairs(pick.SLOT_NAMES) do
      if n == slot_name then out[slot] = h end
    end
  end
  return out
end

-- The owned piece named in `names` (the first we hold), for the element rules.
local function owned_named(names)
  for _, n in ipairs(names) do
    for _, o in ipairs(state.owned or {}) do
      if o.name == n then return { name = n } end
    end
  end
end

-- The element rules over a casting set's pieces: the element's staff (affinity; up to level 75, mages), the obi when
-- the day or the weather is the element.
local OBI_SETS = { Nuke = true, Nuke_MB = true, Cure = true, DrainAspir = true, Divine = true, Dark = true,
  Ninjutsu_Nuke = true, BluMag = true, QuickDraw = true, MagicAcc = true, Enfeebling_MND = true,
  Enfeebling_INT = true }
-- game.time().weekday (0 Firesday .. 7 Darksday) -> the day's element.
local DAY_ELEMENT = { [0] = "fire", "earth", "water", "wind", "ice", "thunder", "light", "dark" }

local function element_gear(pieces, set_name, el)
  if not el or not OBI_SETS[set_name] then return end
  if sets.MAGE_JOBS[state.job] and (state.level or 0) <= 75 then
    local staves = sets.STAVES[el]
    local staff = owned_named({ staves[2], staves[1] })
    if staff then pieces[0] = staff; pieces[1] = nil end
  end
  local t = M.H.time() or {}
  local weather = M.H.weather()
  local day_el = DAY_ELEMENT[t.weekday or -1]
  local w_el = weather and res and res.weather_element and sets.ELEMENT_ID[res.weather_element(weather) or -1]
  if day_el == el or w_el == el then
    local obi = owned_named({ sets.OBIS[el], sets.OBI_ALL })
    if obi then pieces[10] = obi end
  end
end

-- A weapon skill's gorget and belt by its skillchain elements (Fotia for any).
local function ws_gear(pieces, ws)
  if not ws or not ws.sc then return end
  local els = {}
  for _, p in ipairs(ws.sc) do
    for _, e in ipairs(sets.SC_ELEMENTS[p] or {}) do els[e] = true end
  end
  local neck, waist = { sets.FOTIA.neck }, { sets.FOTIA.waist }
  for e in pairs(els) do
    neck[#neck + 1] = sets.GORGETS[e]
    waist[#waist + 1] = sets.BELTS[e]
  end
  pieces[9] = owned_named(neck) or pieces[9]
  pieces[10] = owned_named(waist) or pieces[10]
end

-- The pieces as core.resolve wants.
local function wants(pieces)
  local w = {}
  for slot, p in pairs(pieces) do
    if p and p.name then w[slot] = { name = p.name, augments = p.augments } end
  end
  return w
end

-- Ammo stays while a bow, gun or crossbow is worn, or while the ammo is thrown (shuriken): another piece there would
-- break the next shot or throw.
local function keep_ammo()
  local worn = core.worn()
  local range = worn[2] and pick.item(worn[2].id)
  local ammo = worn[3] and pick.item(worn[3].id)
  return (range and (range.skill == 25 or range.skill == 26)) or (ammo and ammo.skill == 27)
end

-- Usable gear the player put on (charges: Warp Ring, Empress Band...) keeps its slot until used or taken off.
local used = {}
local function keep_usable(pieces)
  local worn = core.worn()
  for slot, w in pairs(worn) do
    local rec = pick.item(w.id)
    if rec and (rec.max_charges or 0) > 0 and not used[w.id] and not core.put_by_us(slot, w) and pieces[slot]
      and pieces[slot].name ~= rec.name then
      pieces[slot] = nil
    end
  end
  for id in pairs(used) do
    local on = false
    for _, w in pairs(worn) do on = on or w.id == id end
    if not on then used[id] = nil end
  end
end

-- Returns how many slots it changed.
local function wear(pieces, style)
  if pieces[3] and keep_ammo() then pieces[3] = nil end
  keep_usable(pieces)
  local list = core.resolve(wants(pieces), { log_names = false })
  core.send(core.packets(list, style or "auto", 8))
  return #list
end

-- Wears a set now (the window's Wear Now).
function M.wear_set(name)
  wear(M.pieces(name), "set")
end

-- The set our status and toggles want between actions.
function M.default_set()
  local p = M.H.player() or {}
  local job_sets = {}
  for _, s in ipairs(M.job_sets(state.job or "")) do job_sets[s] = true end
  local modes = M.modes()
  local function first(...)
    for _, s in ipairs({ ... }) do
      if job_sets[s] then return s end
    end
  end
  if modes.pdt and job_sets.PDT then return "PDT" end
  if modes.mdt and job_sets.MDT then return "MDT" end
  -- A job with no TP set (BLM, SMN...) stays in its Idle set while engaged.
  if p.status == 1 then
    if modes.hybrid then return first("TP_Hybrid", "TP_MNK", "TP", "Idle") end
    if modes.acc then return first("TP_Acc", "TP_MNK", "TP", "Idle") end
    if M.H.pet() then return first("TP_Pet", "Automaton", "TP_MNK", "TP", "Idle") end
    return first("TP_MNK", "TP", "Idle")
  end
  if p.status == 33 then return first("Resting", "Idle") end
  if M.H.pet() then return first("Idle_Avatar", "Idle_Luopan", "Idle_Pet", "Idle") end
  return "Idle"
end

-- ---- Actions ----

local busy_until = 0
-- An action wore its sets: the status set goes back on once it ends.
local restore = false

-- Wearing the sets: the settings, and the player turned it on in the window (nothing moves after an update until
-- they do).
function M.loaded()
  return M.H.on() and M.active() and state.job ~= nil and next(state.built) ~= nil
end

-- The sets an action wears: {precast, midcast} names, and its element / weapon skill.
function M.route(act)
  local job_sets = {}
  for _, s in ipairs(M.job_sets(state.job)) do job_sets[s] = true end
  local modes = M.modes()
  if act.category == 3 then
    local sp = M.H.spell(act.param)
    if not sp then return nil end
    sp.id = sp.id or act.param
    local r = sets.spell_sets(sp, blu)
    if r[2] == "Nuke" and modes.mb and job_sets.Nuke_MB then r[2] = "Nuke_MB" end
    if r[2] == "Nuke" and modes.macc and job_sets.MagicAcc then r[2] = "MagicAcc" end
    return { job_sets[r[1]] and r[1] or nil, job_sets[r[2]] and r[2] or nil, element = sets.ELEMENT_ID[sp.element or -1],
      cast = sp.cast_time }
  elseif act.category == 7 then
    local id = act.param
    local ws = wslist[id]
    local own = "WS:" .. id
    if job_sets[own] then return { nil, own, ws = ws } end
    if ws and ws.kind == "ranged" and job_sets.RangedWS then return { nil, "RangedWS", ws = ws } end
    return { nil, job_sets.WS and "WS" or nil, ws = ws }
  elseif act.category == 9 then
    local a = M.H.ability(core.res_id(act))
    if not a then return nil end
    local r = sets.ability_sets(a.name, job_sets)
    return { nil, r[1] }
  elseif act.category == 16 then
    return { job_sets.Preshot and "Preshot" or nil, job_sets.Midshot and "Midshot" or nil }
  end
end

function M.action(act)
  if not M.loaded() or act.kind == "item" then return end
  local r = M.route(act)
  local off
  for k = 1, 2 do
    if r and r[k] and M.set_off(state.job, r[k]) then off, r[k] = r[k], nil end
  end
  if not r or (not r[1] and not r[2]) then
    if act.category == 7 and M.H.ws_line() then
      local a = M.H.ability(act.param)
      local ws = a and a.name or ("weapon skill " .. act.param)
      local def = off and M.set_def(off)
      chat.add(off and ("Gearshift: %s, the %s set is turned off."):format(ws, def and def.label or off)
        or ("Gearshift: no set for " .. ws .. "."))
    end
    return
  end
  if r[1] then wear(M.pieces(r[1]), "auto") end
  local main
  if r[2] then
    main = M.pieces(r[2])
    element_gear(main, r[2], r.element)
    if r.ws then
      if r.ws.kind == "magic" then element_gear(main, "Nuke", r.ws.element) end
      ws_gear(main, r.ws)
    end
  end
  -- A weapon skill or an ability lands at once: its set goes first (the server also refuses weapons and ammo once a
  -- weapon skill has started). A spell's or a shot's comes after, for the cast.
  local instant = act.category == 7 or act.category == 9
  local changed = main and instant and wear(main, "single")
  if act.category == 7 and M.H.ws_line() then
    local a = M.H.ability(act.param)
    local ws = a and a.name or ("weapon skill " .. act.param)
    local def = r[2] and M.set_def(r[2])
    local set = def and def.label or r[2]
    if changed == 0 then
      chat.add(string.format("Gearshift: %s, the %s set already on.", ws, set))
    else
      chat.add(string.format("Gearshift: %s, the %s set on before it (%d piece%s).", ws, set, changed,
        changed == 1 and "" or "s"))
    end
  end
  core.H.inject(act.packet)
  if main and not instant then wear(main, "single") end
  -- Held until the action ends (its finish or interruption below), at most its cast time and a margin.
  busy_until = clock() + math.max(3, (r.cast or 0) + 2)
  restore = true
  return false
end

local DONE = { [2] = true, [3] = true, [4] = true, [5] = true, [6] = true, [14] = true, [15] = true }
function M.on_action(a)
  if not M.loaded() then return end
  local p = M.H.player()
  if not p or a.actor ~= p.id then return end
  -- A finish, or an interrupted cast / shot (param 28787).
  if DONE[a.category] or ((a.category == 8 or a.category == 12) and a.param == 28787) then busy_until = 0 end
  -- A worn charged piece used (category 5, the item's id): it is let go, and the status set comes back (a potion or
  -- food changes nothing).
  if a.category == 5 and a.param then
    for slot, w in pairs(core.worn()) do
      local rec = pick.item(w.id)
      if w.id == a.param and rec and (rec.max_charges or 0) > 0 and not core.put_by_us(slot, w) then
        used[a.param] = true
        restore = true
      end
    end
  end
end

-- Between actions: the status's set, and the Movement set's moving pieces while we run.
local last_sig
local last_default, last_pos
local function moving()
  local p = M.H.player()
  local pos = p and p.pos
  if not pos then return false end
  local moved = last_pos and ((pos.x - last_pos.x) ^ 2 + (pos.z - last_pos.z) ^ 2) > 0.01
  last_pos = { x = pos.x, z = pos.z }
  return moved or false
end

-- The status set is worn when it changes (the status, a toggle, the level's picks, running) or after an action, not
-- every tick: a piece changed by hand stays on until then.
function M.tick()
  if not M.loaded() or clock() < busy_until then return end
  local name = M.default_set()
  if M.set_off(state.job, name) then
    last_sig = nil
    return
  end
  -- Not while it is being built: half a set would be worn, then the whole one.
  if not state.built[name] then
    M.want_first(name)
    return
  end
  local pieces = M.pieces(name)
  if moving() then
    local mv = not M.set_off(state.job, "Movement") and state.built.Movement
    if mv then
      for slot, o in pairs(mv.slots) do
        if o.pick and (o.pick.s.stats.move or 0) > 0 then pieces[slot] = { name = pick.item(o.pick.id).name } end
      end
    end
  end
  last_default = name
  local sig = {}
  for slot = 0, 15 do sig[#sig + 1] = pieces[slot] and pieces[slot].name or "" end
  sig = name .. "|" .. table.concat(sig, "|")
  if sig == last_sig and not restore then return end
  last_sig, restore = sig, false
  wear(pieces, "auto")
end

function M.current() return last_default end

-- //gearshift mode <hybrid|acc|pdt|mdt|mb|macc> toggles one; "off" clears them.
function M.toggle(mode)
  local modes = M.modes()
  if mode == "off" then
    for k in pairs(modes) do modes[k] = nil end
    return "toggles off"
  end
  modes[mode] = not modes[mode] or nil
  return mode .. (modes[mode] and " on" or " off")
end

return M
