-- Exit Markers: Outline draws the footprint and posts only; Curtain draws a still sheet along the box's long middle,
-- set on the floor under the box's middle once per zone line (it stays put as we move), clear at the ground line, the
-- top and both ends, its rows rising for every height; a zone line shown stays shown 10 yalms past the range.

E, tick, lines, quads, floors, ramp, wall = {}, nil, {}, {}, 0, false, false
S = { on = true, style = "Outline", height = 3, range = 60 }
settings = { get = function(k) return S[k] end }
events = { on = function(n, f) E[n] = f end }
timer = { every = function(_, f) tick = f end }
draw = {
  line = function(id, s) lines[id] = s end,
  quad = function(id, s) quads[id] = s end,
  remove = function(id) lines[id], quads[id] = nil, nil end,
}
local me = { x = 0, y = -5, z = 0 }
game = {
  player = function() return { pos = me } end,
  -- One box 12 long (x) by 2 deep (z), its floor at y 0 (y down: it reaches 4 up from 2 below).
  zone_lines = function()
    return { {
      name = "zaaazbbb", centre = { x = 10, y = -1, z = 0 }, size = { x = 12, y = 6, z = 2 }, yaw = 0,
      corners = { { x = 4, y = 2, z = -1 }, { x = 16, y = 2, z = -1 }, { x = 16, y = 2, z = 1 }, { x = 4, y = 2, z = 1 } },
    } }
  end,
  -- Inside the walls past x 14 the nearest surface is a wall's top: above where we ask from a yalm over the box's
  -- middle (not a floor), and below the box's top (taken only when no column has a floor from the middle).
  floor = function(x, z, y)
    floors = floors + 1
    assert(y == -2 or y == -4, "the floor asked from " .. y .. ", not a yalm above the box's middle or its top")
    if wall and x < 7 then
      -- The box reaches into a wall at its low-x side: a ledge 1.9 above the road, below where we ask from.
      return -1.9
    end
    if ramp then
      -- Ground rising 0.5 a yalm from x 4: past x 10 it is above a yalm over the box's middle.
      local g = -0.5 * (x - 4)
      if g >= y then return g end
      return nil
    end
    if x > 14 then return -3 end
    return 0.25 * x / 16
  end,
}
load(TEST.source("init.lua"), "@init.lua")()

local function count(t) local n = 0; for _ in pairs(t) do n = n + 1 end; return n end

tick()
assert(count(lines) == 8 and count(quads) == 0, "Outline drew more than the outline")

S.style = "Curtain"
E.settings_changed()
assert(count(lines) == 0, "Curtain left the outline")
assert(count(quads) > 0, "Curtain drew nothing")
local sampled = floors
assert(sampled > 0, "Curtain never asked for the floor")
local top, peak = math.huge, 0
for _, q in pairs(quads) do
  for k, p in ipairs(q.corners) do
    -- Along the middle (z 0), within the box's length.
    assert(p.z == 0 and p.x >= 4 - 1e-6 and p.x <= 16 + 1e-6, "a curtain corner off the box's middle")
    local a = q.colours[k][4]
    peak = math.max(peak, a)
    top = math.min(top, p.y)
    -- Clear at both ends and at the top (3 up from a floor near 0) and under the floor.
    if math.abs(p.x - 4) < 1e-6 or math.abs(p.x - 16) < 1e-6 then assert(a == 0, "an end not clear") end
    if p.y < -2.9 then assert(a == 0, "the top not clear") end
    -- The ground line: the bottom row, on the floor under each column (the last floor before the wall past x 14).
    local fy = 0.25 * math.min(p.x, 13) / 16
    assert(p.y >= -3.01, "a corner above the curtain's height: a wall top taken for the floor")
    assert(not (p.x > 14 and p.y > -2.9 and p.y < -2.5 and a > 0), "a wall top taken for the floor")
    if p.y >= fy - 1e-6 and p.y <= 0.25 then assert(a == 0, "the ground line not clear") end
  end
end
assert(peak > 0 and peak <= 110, "peak alpha " .. peak)
assert(top < -2.5, "the curtain is not 3 tall")

-- We move up and down within the box: the curtain stays where it was (no floor asked again).
local before = {}
for id, q in pairs(quads) do before[id] = q.corners[1].y end
me.y = -2
tick()
assert(floors == sampled, "the floor was asked again as we moved")
for id, q in pairs(quads) do assert(before[id] == q.corners[1].y, "the curtain moved as we moved") end

-- Every Curtain Height keeps its rows rising (no fold drawn twice over itself).
for _, h in ipairs({ 1, 1.5, 3, 8 }) do
  S.height = h
  E.settings_changed()
  for id, q in pairs(quads) do
    -- corners 1, 2 bottom of the quad, 3, 4 top: the top higher (smaller y).
    assert(q.corners[4].y < q.corners[1].y, ("height %s: quad %s folds"):format(h, id))
  end
end
S.height = 3

-- Out of range: drawn while within 10 yalms past it once shown, gone beyond; not shown again until within range.
S.range = 20
me.x, me.z = 10, 25
tick()
assert(count(quads) > 0, "shown at 25 yalms with range 20 after being shown")
me.z = 31
tick()
assert(count(quads) == 0, "still drawn 31 yalms away")
me.z = 25
tick()
assert(count(quads) == 0, "drawn again at 25 yalms before coming within range")
-- Outline keeps the plain range.
S.style = "Outline"
me.z = 0
tick()
me.z = 25
tick()
assert(count(lines) == 0, "Outline kept past its range")
S.style = "Curtain"
me.z = 0
S.range = 60
tick()


-- A new zone asks again; off draws nothing.
E.zone_change()
assert(floors == 2 * sampled, "a new zone kept the old floors")

-- Ground rising across the box: the high end's columns found from the box's top, following the slope (to x 12,
-- where it reaches the box's top).
ramp = true
E.zone_change()
local bottom = {}
for _, q in pairs(quads) do
  for _, p in ipairs(q.corners) do
    local k = ("%.3f"):format(p.x)
    bottom[k] = math.max(bottom[k] or -math.huge, p.y)
  end
end
for k, y in pairs(bottom) do
  local x = tonumber(k)
  if x <= 12 then
    assert(math.abs(y + 0.5 * (x - 4)) < 1e-6, ("the curtain's foot at x %.1f is at %.2f, not on the ramp"):format(x, y))
  end
end
ramp = false

-- The box reaches into a wall at one side (wider than the way through): the wall's ledge is no floor, the curtain stays
-- on the road the middle stands on.
wall = true
E.zone_change()
local foot = {}
for _, q in pairs(quads) do
  for _, p in ipairs(q.corners) do
    local k = ("%.3f"):format(p.x)
    foot[k] = math.max(foot[k] or -math.huge, p.y)
  end
end
for k, y in pairs(foot) do
  local x = tonumber(k)
  -- Road from x 7 to 14 (walls past both): the columns over the walls take the nearest road column's floor.
  local fy = 0.25 * math.max(7, math.min(x, 14)) / 16
  assert(math.abs(y - fy) < 1e-6, ("the curtain's foot at x %.1f is at %.2f, not on the road"):format(x, y))
end
wall = false
S.on = false
tick()
assert(count(quads) == 0 and count(lines) == 0, "off still draws")
