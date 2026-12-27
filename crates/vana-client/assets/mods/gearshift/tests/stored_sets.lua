-- Gearshift's built sets are stored per job: a new session wears them at once without indexing or building, a bag
-- change leaves them as built while the window is closed, and opening the window builds and stores them again.

local sent = {}
local now = 0
clock = function() return now end
local HEAD, RING = 1 << 4, (1 << 13) | (1 << 14)
local WHM, ALL = 1 << 3, 0x1fe
local ITEMS = {
  [1001] = { name = "Fast Hat", slots = HEAD, jobs = WHM, races = ALL, level = 1, description = 'DEF:5 "Fast Cast"+5%' },
  [1002] = { name = "Healer Hat", slots = HEAD, jobs = WHM, races = ALL, level = 40, description = 'DEF:6 MND+3\n"Cure" potency +10%' },
  [1003] = { name = "Plain Hat", slots = HEAD, jobs = WHM, races = ALL, level = 1, description = "DEF:10" },
  [1004] = { name = "Mender Hat", slots = HEAD, jobs = WHM, races = ALL, level = 10, description = 'DEF:4 MND+2\n"Cure" potency +5%' },
  [1005] = { name = "Shop Hat", slots = HEAD, jobs = WHM, races = ALL, level = 20, description = 'DEF:4 MND+3\n"Cure" potency +8%' },
  [1006] = { name = "Mind Ring", slots = RING, jobs = WHM, races = ALL, level = 1, description = "MND+4" },
  [1007] = { name = "Korin Obi", slots = 1 << 10, jobs = WHM, races = ALL, level = 71, description = "DEF:7" },
  [1008] = { name = "Warp Ring", slots = RING, jobs = WHM, races = ALL, level = 1, description = "", max_charges = 1 },
}
local BAG = { { slot = 1, id = 1001 }, { slot = 2, id = 1002 }, { slot = 3, id = 1003 }, { slot = 4, id = 1004 },
  { slot = 5, id = 1006 }, { slot = 6, id = 1007 }, { slot = 7, id = 1008 } }
local EQUIP = {}
local level = 75
game = {
  player = function() return { name = "Tester", id = 100, index = 1, main_job = 3, main_level = level, sub_job = 0,
    status = 0, pos = { x = 0, y = 0, z = 0 } } end,
  entity = function() return { race = 1 } end,
  entities = function() return {} end,
  equipment = function() return EQUIP end,
  items = function(bag)
    if bag ~= 0 then return {} end
    local t = {}
    for _, b in ipairs(BAG) do t[#t + 1] = { bag = 0, slot = b.slot, id = b.id, count = 1, locked = 0 } end
    return t
  end,
  time = function() return { weekday = WEEKDAY } end, weather = function() return 0 end, buffs = function() return {} end,
}
res = setmetatable({
  item = function(id) return ITEMS[id] end,
  spell = function(id) if id == 1 then return { name = "Cure", kind = 1, skill = 33, element = 6 } end end,
  job = function(id) return ({ "WAR", "MNK", "WHM" })[id] end,
}, { __index = function() return function() return nil end end })
storage = { character = { builder = { jobs = {}, modes = {} } } }
WEEKDAY = 6
settings = { get = function(k) if k == "cap" then return "Auto" end return true end }
packets.inject_out = function(d) sent[#sent + 1] = d end

local run = require("src.build.run")
local core = require("src.core")
run.RANGES = { { 1001, 1010 } }
local function settle()
  run.refresh()
  for _ = 1, 80 do run.frame() end
end
settle()
local st = storage.character.builder.stored
assert(st and st.jobs.WHM and st.jobs.WHM.sets.Cure, "the built sets not stored")

-- A new session: the stored sets are worn at once, the item list never indexed and nothing built.
local fresh = { index = {}, range = 1, ready = false, building = false, su = 0, built = {}, queue = {}, names = {},
  fresh = {}, need_cands = false }
for k in pairs(run.state) do run.state[k] = nil end
for k, v in pairs(fresh) do run.state[k] = v end
run.refresh()
for _ = 1, 80 do run.frame() end
assert(not run.state.ready and not run.state.building, "indexed or built again at login")
assert(run.state.built.Cure and run.state.built.Cure.stored, "the stored Cure set not loaded")
local function cast()
  return core.parse_action({ id = 0x01A, data = packets.build(0x01A, string.pack("<I4I2I2I4fff", 100, 1, 3, 1, 0, 0, 0)) })
end
local function hats()
  local out = {}
  for _, d in ipairs(sent) do
    if (string.unpack("<I2", d) & 0x1ff) == 0x050 and string.unpack("B", d, 6) == 4 then
      out[#out + 1] = string.unpack("B", d, 5)
    end
  end
  return table.concat(out, ",")
end
run.set_active(true)
sent, core.sent = {}, {}
assert(run.action(cast()) == false)
-- Fast Hat (bag index 1) before the cast, Healer Hat (index 2) after it, as built.
assert(hats() == "1,2", hats())

-- The Healer Hat gone from the bags: the set stays as built while the window is closed.
table.remove(BAG, 2)
run.refresh()
for _ = 1, 80 do run.frame() end
assert(run.state.built.Cure.stored and not run.state.building, "rebuilt with the window closed")

-- The window opened: rebuilt from the bags as they are, and stored again.
run.opened()
for _ = 1, 80 do run.frame() end
local cure = run.state.built.Cure
assert(not cure.stored and ITEMS[cure.slots[4].pick.id].name ~= "Healer Hat", "not rebuilt when the window opened")
local head
for _, s in ipairs(storage.character.builder.stored.jobs.WHM.sets.Cure.slots) do
  if s.slot == 4 then head = s.id end
end
assert(head == cure.slots[4].pick.id, "the rebuilt set not stored: " .. tostring(head))

-- A job with nothing stored, its bags not in yet at login: the first build goes on while the bags change and stops
-- only once they have been still for a while.
local saved_bag = BAG
BAG = {}
storage.character.builder.stored.jobs.WHM = nil
for k in pairs(run.state) do run.state[k] = nil end
for k, v in pairs(fresh) do run.state[k] = v end
run.refresh()
for _ = 1, 80 do run.frame() end
assert(run.state.building, "the first build stopped before the bags settled")
BAG = saved_bag
table.insert(BAG, 2, { slot = 2, id = 1002 })
run.refresh()
for _ = 1, 80 do run.frame() end
local stored_head
for _, s in ipairs(storage.character.builder.stored.jobs.WHM.sets.Cure.slots) do
  if s.slot == 4 then stored_head = s.id end
end
assert(stored_head == 1002, "the late bags not built into the stored set: " .. tostring(stored_head))
now = now + run.FIRST_SETTLE + 1
run.frame()
assert(not run.state.building, "the first build never stopped")
