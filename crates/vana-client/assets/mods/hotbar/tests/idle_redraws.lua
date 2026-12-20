-- Hotbars idle redraws: recasts skip unchanged draws, duplicate suggestions are ignored, and glow pulses throttle.

local now = 100
os.clock = function() return now end

local FRAME = {}
events = {
  on = function(n, f)
    FRAME[n] = FRAME[n] or {}
    FRAME[n][#FRAME[n] + 1] = f
    return { n, f }
  end,
  off = function(h)
    if type(h) ~= "table" then return end
    local list = FRAME[h[1]]
    for i, f in ipairs(list or {}) do
      if f == h[2] then table.remove(list, i); break end
    end
  end,
  emit = function(n, ...)
    for _, f in ipairs(FRAME[n] or {}) do f(...) end
  end,
}

local OVER = { on = true, visible = true, display = "Window", bars = 1, slots = 4, size = 40, gap = 4,
  show_keys = false, pad_size = 36, pad_autohide = false }
local real_get = settings.get
settings.get = function(k) if OVER[k] ~= nil then return OVER[k] end return real_get(k) end

local RECASTS = { spells = {}, abilities = {}, totals = { spells = {}, abilities = {} } }
res = setmetatable({
  spell = function(id) if id == 1 then return { name = "Cure", kind = 1, mp = 8 } end end,
  job = function(id) return ({ [5] = "RDM" })[id] end,
}, { __index = function() return function() end end })
game = setmetatable({
  player = function() return { main_job = 5, sub_job = 0, mp = 100, tp = 0 } end,
  recasts = function() return RECASTS end,
}, { __index = function() return function() return {} end end })

local SCREEN = { width = 1920, height = 1080, ui_scale = 1 }
local hud_draws = 0
local real_hud = hud
hud = setmetatable({
  screen = function() return SCREEN end,
  rect = function() hud_draws = hud_draws + 1 end,
  text = function() hud_draws = hud_draws + 1 end,
  icon = function() hud_draws = hud_draws + 1 end,
  remove = function() end,
  on = function() end,
}, { __index = real_hud or {} })

local updates = 0
local last_draw
ui.window = function() end
ui.on = function() end
ui.open = function() end
ui.close = function() end
ui.is_open = function() return true end
ui.update = function(_, _, spec)
  updates = updates + 1
  last_draw = spec and spec.draw
end
storage = { character = { hb_shown = 1 }, account = {}, save = function() end }
timer.after = function() end
timer.every = function() end
chat = { add = function() end }
input.pad = function() return { connected = false, buttons = {} } end
input.on_pad = function() return 1 end

local data = require("src.data")
data.init({ read = function() return nil end, write = function() end, decode = json.decode, encode = json.encode })
local cure_id = data.save_entry("RDM", nil, { name = "Cure", action = { kind = "ma", name = "Cure", target = "t" },
  lines = { '/ma "Cure" <t>' } })
data.assign("RDM", nil, 1, 1, cure_id)

local bar = require("src.bar")
bar.hooks = { changed = function() end, open_manager = function() end }
bar.rebuild()
local base_updates = updates
assert(base_updates == 1, "rebuild draws once")

-- Idle recast polls skip draw().
bar.recasts()
bar.recasts()
assert(updates == base_updates, "unchanged recasts skip ui.update")

-- A recast change triggers a redraw, then stays quiet while steady.
RECASTS.spells[1] = 3
RECASTS.totals.spells[1] = 6
bar.recasts()
assert(updates == base_updates + 1, "new recast triggers redraw")
bar.recasts()
assert(updates == base_updates + 1, "steady recast skips redraw")
RECASTS.spells[1] = nil

-- Duplicate suggestions are skipped; glow pulses throttle to ~10 Hz once bars are stationary.
events.emit("suggestions", { { kind = "spell", id = 1 } })
local after_sugg = updates
assert(after_sugg == base_updates + 2, "new suggestion draws immediately")
events.emit("suggestions", { { kind = "spell", id = 1 } })
assert(updates == after_sugg, "identical suggestion batch skips redraw")

now = now + 0.016
events.emit("frame")
now = now + 0.016
events.emit("frame")
assert(updates == after_sugg, "glow does not redraw every 60fps frame")
now = now + 0.11
events.emit("frame")
assert(updates == after_sugg + 1, "glow redraws after GLOW_INTERVAL")

-- Gamepad recasts also skip unchanged draws.
local mode = require("src.mode")
mode.set("gamepad")
local pad = require("src.pad")
data.pad_assign("RDM", nil, "lt", "a", cure_id)
pad.rebuild()
local pad_base = updates
pad.recasts()
pad.recasts()
assert(updates == pad_base, "unchanged pad recasts skip ui.update")
RECASTS.spells[1] = 2
RECASTS.totals.spells[1] = 6
pad.recasts()
assert(updates == pad_base + 1, "pad recast change triggers redraw")

-- Overlay mode redraws on window resize or UI scale change even when recasts are unchanged.
RECASTS.spells[1] = nil
OVER.display = "Overlay"
mode.set("keyboard")
bar.rebuild()
hud_draws = 0
bar.recasts()
assert(hud_draws == 0, "steady overlay bar recasts skip hud redraw")
SCREEN.width = 2560
bar.recasts()
assert(hud_draws > 0, "overlay bar redraws on window width change")
hud_draws = 0
bar.recasts()
assert(hud_draws == 0, "overlay bar settles after resize")
SCREEN.ui_scale = 1.5
bar.recasts()
assert(hud_draws > 0, "overlay bar redraws on ui_scale change")

mode.set("gamepad")
pad.rebuild()
hud_draws = 0
pad.recasts()
assert(hud_draws == 0, "steady overlay pad recasts skip hud redraw")
SCREEN.width = 1920
pad.recasts()
assert(hud_draws > 0, "overlay pad redraws on window width change")
