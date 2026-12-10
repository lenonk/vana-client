-- Exit Markers: Outline draws the footprint and posts only; Curtain draws a still sheet along the box's long middle,
-- set on the floor under each column once per zone line (it stays put as we move; the road, not a wall's ledge, a post
-- on it or a roof over it), clear at the ground line, the top and both ends, its rows rising for every height; a zone
-- line shown stays shown 10 yalms past the range; without draw.quad it draws the outline.

E, tick, lines, quads, asks, ramp, wall, shape = {}, nil, {}, {}, 0, false, false, nil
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
-- The surfaces over x (heights, y down). Inside the walls past x 14 the only one is a wall's top: above a yalm over
-- the box's middle (not a floor) and below the box's top (taken only when no column has a floor from the middle).
local function surfaces(x)
  if shape then return shape(x) end
  if wall and x < 7 then
    -- The box reaches into a wall at its low-x side: a ledge 1.9 above the road, below a yalm over the middle.
    return { -1.9 }
  end
  if ramp then
    -- Ground rising 0.5 a yalm from x 4: past x 8 it is above a yalm over the box's middle, past x 12 above its top.
    return { -0.5 * (x - 4) }
  end
  if x > 14 then return { -3 } end
  return { 0.25 * x / 16 }
end
game = {
  player = function() return { pos = me } end,
  -- One box 12 long (x) by 2 deep (z), its floor at y 0 (y down: it reaches 4 up from 2 below).
  zone_lines = function()
    return { {
      name = "zaaazbbb", centre = { x = 10, y = -1, z = 0 }, size = { x = 12, y = 6, z = 2 }, yaw = 0,
      corners = { { x = 4, y = 2, z = -1 }, { x = 16, y = 2, z = -1 }, { x = 16, y = 2, z = 1 }, { x = 4, y = 2, z = 1 } },
    } }
  end,
  -- As the client's (Ground::settle): the highest surface from 2 above y down; else the lowest from 2 below y up to
  -- 13; else the nearest.
  floor = function(x, z, y)
    asks = asks + 1
    assert(y == 0, "the floor asked from " .. y .. ", not 2 below a yalm above the box's middle")
    local down, up, near
    for _, h in ipairs(surfaces(x)) do
      if h >= y - 2 and h < y + 50 and (not down or h < down) then down = h end
      if h <= y + 2 and h > y - 13 and (not up or h > up) then up = h end
      if not near or math.abs(h - y) < math.abs(near - y) then near = h end
    end
    return down or up or near
  end,
  -- Straight up or down only: the surface nearest `a` strictly between `a` and `b` (as the client's).
  raycast = function(a, b)
    asks = asks + 1
    assert(a.x == b.x and a.z == b.z, "not a vertical ray")
    local lo, hi, best = math.min(a.y, b.y), math.max(a.y, b.y), nil
    for _, h in ipairs(surfaces(a.x)) do
      if h > lo and h < hi and (not best or math.abs(h - a.y) < math.abs(best - a.y)) then best = h end
    end
    if best then return { x = a.x, y = best, z = a.z, distance = math.abs(best - a.y) } end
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
local sampled = asks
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
assert(asks == sampled, "the floor was asked again as we moved")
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
assert(asks == 2 * sampled, "a new zone kept the old floors")

-- Ground rising across the box: the high end's columns found going up from a yalm over the box's middle, following
-- the slope until it reaches the box's top at x 12.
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
  if x < 12 then
    assert(math.abs(y + 0.5 * (x - 4)) < 1e-6, ("the curtain's foot at x %.1f is at %.2f, not on the ramp"):format(x, y))
  end
end
ramp = false

-- The box reaches into a wall at one side (wider than the way through): the wall's ledge is no floor, the curtain stays
-- on the road.
local function feet()
  local foot = {}
  for _, q in pairs(quads) do
    for _, p in ipairs(q.corners) do
      local k = ("%.3f"):format(p.x)
      foot[k] = math.max(foot[k] or -math.huge, p.y)
    end
  end
  return foot
end
local function on(what, want)
  E.zone_change()
  for k, y in pairs(feet()) do
    local x = tonumber(k)
    local fy = want(x)
    assert(math.abs(y - fy) < 1e-6, ("%s: the curtain's foot at x %.1f is at %.2f, not %.2f"):format(what, x, y, fy))
  end
end

-- Road from x 7 to 14 (walls past both): the columns over the walls take the nearest road column's floor.
wall = true
on("a wall's ledge", function(x) return 0.25 * math.max(7, math.min(x, 14)) / 16 end)
wall = false

-- A post on the road at the box's middle: the road either side wins, the post's column takes its neighbour's floor.
shape = function(x) return { math.abs(x - 10) < 1e-6 and -1.9 or 0 } end
on("a post", function() return 0 end)

-- The road found only from the box's top (above where we ask from the middle) from x 8, a wall's slope found from the
-- middle below x 8: the longer road wins.
shape = function(x) return { x < 8 and -1.0 or -3 } end
on("a road found from the top", function() return -3 end)

-- The road to x 11, no floor from x 12 to 14, a wall's slope past it: the gap ends the road, the slope is not kept.
shape = function(x)
  if x <= 11 then return { 0 } end
  if x < 15 then return {} end
  return { -1.6 }
end
on("a gap before a wall", function() return 0 end)

-- A roof over the whole line inside the box, 0.5 under its top (1.5 above a yalm over its middle): the curtain stands
-- on the ground, not on the roof.
shape = function() return { -3.5, 0 } end
on("a roof", function() return 0 end)

-- Ground rising across the box under a roof inside it: the high end's columns follow the ramp up to the roof.
shape = function(x)
  local g = -0.5 * (x - 4)
  if g > -3.9 then return { -3.9, g } end
  return { -3.9 }
end
on("a ramp under a roof", function(x) return math.max(-3.9, -0.5 * (x - 4)) end)
shape = nil

-- A client without draw.quad (1.0.16 and older): Curtain and Both draw the outline and never call it.
local quad = draw.quad
draw.quad = nil
for _, style in ipairs({ "Curtain", "Both" }) do
  S.style = style
  E.settings_changed()
  assert(count(lines) == 8 and count(quads) == 0, style .. " without draw.quad did not draw the outline alone")
end
draw.quad, S.style = quad, "Curtain"

S.on = false
tick()
assert(count(quads) == 0 and count(lines) == 0, "off still draws")
