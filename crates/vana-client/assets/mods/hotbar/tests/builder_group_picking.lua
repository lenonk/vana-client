-- Hotbars' group building in the Builder: a search for several names, members picked by clicking, Add All Shown,
-- Move Up and Remove in the group's own list, and a group of system commands.

local spells = {
  [1] = { name = "Ayame", kind = 8, mp = 0, cast_time = 1, recast = 1, targets = 1 },
  [2] = { name = "Kupipi", kind = 8, mp = 0, cast_time = 1, recast = 1, targets = 1 },
  [3] = { name = "Zeid", kind = 8, mp = 0, cast_time = 1, recast = 1, targets = 1 },
}
res = setmetatable({ spell = function(id) return spells[id] end, ability = function() end,
  job = function(id) return ({ [22] = "RUN" })[id] end }, { __index = function() return function() end end })
game = setmetatable({ player = function() return { main_job = 22, sub_job = 0 } end,
  spells = function() return { 1, 2, 3 } end, abilities = function() return {} end,
  find_items = function() return {} end,
  recasts = function() return { spells = {}, abilities = {}, totals = { spells = {}, abilities = {} } } end },
  { __index = function() return function() return {} end end })
chat = { add = function() end }
local on_window = ui.on
ui.on = function(id, f)
  if id == "manager" then H = f end
  on_window(id, f)
end
local data = require("src.data")
data.init({ read = function() return nil end, write = function() end, decode = json.decode, encode = json.encode })
local builder = require("src.builder")
local manager = require("src.manager")
manager.hooks = { changed = function() end, rebind = function() end }
manager.open()

local function press(id, index) H("manager", { kind = "press", id = id, index = index }) end
local function click(index) H("manager", { kind = "select", id = "found", index = index }) end
local function kind(k) H("manager", { kind = "set", id = "btype", index = builder.type_index(k) }) end
local function search(text)
  ui.update("manager", "q", { text = text })
  H("manager", { kind = "edit", id = "q", text = text })
end
local function names(entry)
  local out = {}
  for k, m in ipairs(entry.group) do out[k] = m.name end
  return table.concat(out, ",")
end

-- Commas separate search terms: any one matching is enough.
local found = {}
for k, e in ipairs(builder.find("trust", " kupipi , zeid,")) do found[k] = e.name end
assert(table.concat(found, ",") == "Kupipi,Zeid", table.concat(found, ","))

-- Pick for a Group starts empty; a click adds a result, another takes it out.
press("lbtn", 1)
kind("trust")
search("kupipi, zeid")
press("grp", 2)
click(2)
click(1)
click(1)
click(1)
-- Show Members, then the second member up one place.
press("grp", 3)
click(2)
press("ord", 1)
-- Show All, Add All Shown (Ayame is new), back to the members and Remove it.
press("grp", 3)
press("grp", 2)
press("grp", 3)
click(3)
press("ord", 3)
press("bbar", 2)
local it = data.library("RUN")[1]
assert(it and names(it.entry) == "Kupipi,Zeid", it and names(it.entry) or "not saved")
assert(it.entry.name == "Kupipi", it.entry.name)

-- Commands group too: the one picked starts it, under its title, and each keeps its own target.
press("lbtn", 1)
kind("cmd")
click(2)
press("grp", 2)
click(1)
press("bbar", 2)
local cmds = data.library("RUN")[2]
assert(cmds and names(cmds.entry) == "Disengage,Attack", cmds and names(cmds.entry) or "not saved")
local first, second = cmds.entry.group[1].action, cmds.entry.group[2].action
assert(first.name == "/attackoff" and first.target == "", first.name .. " " .. first.target)
assert(second.name == "/attack" and second.target == "t", second.name .. " " .. second.target)
