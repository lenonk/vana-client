-- Zone lines marked in the world (ZoneLines): each box that zones us when touched, for the ones within range.
-- Outline: its footprint at our feet' height (its floor when we stand above or below it) and a short post at each
-- corner. Curtain: a soft sheet of light standing along its long middle on the ground, clear at the ground line,
-- brightest a little above it and gone at the top and toward both ends; still (no animation), so nothing flickers.

local POST = 2.0
local FADE = 3.0 -- yalms over which a curtain fades out toward its ends
local STEP = 1.0 -- the most yalms between the curtain's columns (each set on the floor under it)
local PEAK = 0.5 -- the curtain's brightest alpha as a share of the colour's
local KEEP = 10 -- yalms past Marker Range a shown curtain stays drawn (so one at the edge never pops on and off)
local drawn = {}
-- The floor under each curtain column, worked out once per zone line and zone from the box itself (so the curtain
-- never moves as we walk).
local floors = {}
-- The zone lines drawn at the last refresh, by index.
local shown = {}

local function colour()
  local c = settings.get("colour") or {}
  return { c.r or c[1] or 110, c.g or c[2] or 220, c.b or c[3] or 255, c.a or c[4] or 220 }
end

local function lerp(a, b, t)
  return { x = a.x + (b.x - a.x) * t, y = a.y + (b.y - a.y) * t, z = a.z + (b.z - a.z) * t }
end

local function len(a, b)
  local dx, dz = b.x - a.x, b.z - a.z
  return math.sqrt(dx * dx + dz * dz)
end

local function outline(i, z, y, col, now)
  local c = {}
  for k, q in ipairs(z.corners) do c[k] = { x = q.x, y = y, z = q.z } end
  for k = 1, 4 do
    local a, b = c[k], c[k % 4 + 1]
    local id = ("zl%d:%d"):format(i, k)
    draw.line(id, { from = a, to = b, colour = col })
    now[id] = true
    -- y is down: the post rises to a smaller y
    draw.line(id .. "p", { from = a, to = { x = a.x, y = a.y - POST, z = a.z }, colour = col })
    now[id .. "p"] = true
  end
end

-- The columns along the box's long middle: {at (on the floor), fade (0..1 toward the ends)}, or nil when no floor
-- is under it.
local function columns(i, z)
  local c = z.corners
  local a, b
  if len(c[1], c[2]) >= len(c[2], c[3]) then
    a, b = lerp(c[1], c[4], 0.5), lerp(c[2], c[3], 0.5)
  else
    a, b = lerp(c[1], c[2], 0.5), lerp(c[4], c[3], 0.5)
  end
  local l = len(a, b)
  local f = math.min(FADE, l / 2)
  -- Stops at both ends, the ends of the fades, and evenly between them at most STEP apart.
  local ts = { 0 }
  if f > 0 then
    local n = math.max(1, math.ceil(f / STEP))
    for k = 1, n do ts[#ts + 1] = f * k / n end
  end
  local mid = l - 2 * f
  if mid > 0 then
    local n = math.max(1, math.ceil(mid / STEP))
    for k = 1, n do ts[#ts + 1] = f + mid * k / n end
  end
  if f > 0 then
    local n = math.max(1, math.ceil(f / STEP))
    for k = 1, n do ts[#ts + 1] = l - f + f * k / n end
  end
  local key = z.name .. i
  local fl = floors[key]
  if fl == false then return nil end
  if not fl then
    fl = {}
    local function at(k) return lerp(a, b, l > 0 and ts[k] / l or 0) end
    -- Each column's floor: the first surface below a yalm above the box's middle. game.floor(x, z, y) looks down
    -- from 2 above y (where feet at y settle), so we pass 2 below that point: else a roof just above it comes back
    -- ahead of the floor. game.floor falls back to the nearest surface, which inside a wall at a gate's sides is
    -- above the point (the wall's top): not a floor. A column without one takes the first surface up from the point
    -- within the box (ground rising across the box, a ramp or stairs), so a roof over it is not taken either.
    local from, top = z.centre.y - 1, z.centre.y - z.size.y / 2
    local found, high = {}, {}
    for k = 1, #ts do
      local p = at(k)
      local v = game.floor(p.x, p.z, from + 2)
      if v and v >= from then
        found[k] = v
      else
        local hit = game.raycast({ x = p.x, y = from, z = p.z }, { x = p.x, y = top, z = p.z })
        if hit then found[k], high[k] = hit.y, true end
      end
    end
    -- A box can be wider than the way through, its ends in the walls, whose slopes and ledges are no floor (Windurst
    -- Woods to East Sarutabaruta: 4 yalms up the wall beside a 3 yalm road); a post or sign can stand on the road.
    -- The road is the longest run of neighbouring columns each within a slope of 1 (plus half a yalm) of the next:
    -- try every column as the start, keep the longest run (then the one with more floors found from the middle, then
    -- the one starting nearest the middle). A column without a floor ends a run.
    local centre = l / 2
    local best, bn, bm, bd
    for s = 1, #ts do
      if found[s] then
        local run, n, m = { [s] = found[s] }, 1, high[s] and 0 or 1
        for dir = -1, 1, 2 do
          local last, k = s, s + dir
          while k >= 1 and k <= #ts and found[k]
            and math.abs(found[k] - found[last]) <= math.abs(ts[k] - ts[last]) + 0.5 do
            run[k], n = found[k], n + 1
            if not high[k] then m = m + 1 end
            last, k = k, k + dir
          end
        end
        local d = math.abs(ts[s] - centre)
        if not best or n > bn or (n == bn and (m > bm or (m == bm and d < bd))) then
          best, bn, bm, bd = run, n, m, d
        end
      end
    end
    if not best then
      -- No floor under it at all (over the void): never drawn as a curtain in this zone.
      floors[key] = false
      return nil
    end
    fl = best
    -- A column without a floor kept takes its nearest kept neighbour's.
    local kept = {}
    for k = 1, #ts do kept[k] = fl[k] end
    for k = 1, #ts do
      if not kept[k] then
        for d = 1, #ts do
          local v = kept[k - d] or kept[k + d]
          if v then fl[k] = v; break end
        end
      end
    end
    floors[key] = fl
  end
  local out = {}
  for k, t in ipairs(ts) do
    local p = lerp(a, b, l > 0 and t / l or 0)
    local e = f > 0 and math.min(t, l - t) / f or 1
    out[k] = { x = p.x, y = fl[k], z = p.z, fade = math.max(0, math.min(1, e)) }
  end
  return out
end

local function curtain(i, z, col, now)
  local h = settings.get("height") or 3
  -- Rows up from the floor (y down): height above it and alpha share, rising in height for every Curtain Height.
  -- The bright row at least 0.4 up, so a bump between two columns cuts the sheet where it is still faint.
  local peak = math.min(0.6, math.max(0.4, 0.2 * h))
  local rows = { { 0, 0 }, { peak, 1 }, { math.max(peak + 0.1, 0.45 * h), 0.4 }, { h, 0 } }
  local cs = columns(i, z)
  if not cs then return end
  local function vert(c, r)
    local a = math.floor(col[4] * PEAK * r[2] * c.fade + 0.5)
    return { x = c.x, y = c.y - r[1], z = c.z }, { col[1], col[2], col[3], a }
  end
  for k = 1, #cs - 1 do
    for r = 1, #rows - 1 do
      local p1, c1 = vert(cs[k], rows[r])
      local p2, c2 = vert(cs[k + 1], rows[r])
      local p3, c3 = vert(cs[k + 1], rows[r + 1])
      local p4, c4 = vert(cs[k], rows[r + 1])
      local id = ("zc%d:%d:%d"):format(i, k, r)
      draw.quad(id, { corners = { p1, p2, p3, p4 }, colours = { c1, c2, c3, c4 } })
      now[id] = true
    end
  end
end

local function refresh()
  local now = {}
  local p = game.player()
  if settings.get("on") and p and p.pos then
    local range, col, style = settings.get("range"), colour(), settings.get("style") or "Outline"
    -- Clients before draw.quad (1.0.16 and older) can't draw a curtain: they show the outline.
    if not draw.quad then style = "Outline" end
    local was = shown
    shown = {}
    for i, z in ipairs(game.zone_lines()) do
      local dx, dz = z.centre.x - p.pos.x, z.centre.z - p.pos.z
      -- Outline keeps 1.0.0's plain range; a curtain, a large area, keeps KEEP more once shown.
      local r = was[i] and style ~= "Outline" and range + KEEP or range
      if dx * dx + dz * dz <= r * r then
        shown[i] = true
        -- The box reaches below the ground: our feet' height while that is within it (y down).
        local top, bottom = z.centre.y - z.size.y / 2, z.centre.y + z.size.y / 2
        local y = math.max(top, math.min(bottom, p.pos.y))
        if style ~= "Curtain" then outline(i, z, y, col, now) end
        if style ~= "Outline" then curtain(i, z, col, now) end
      end
    end
  else
    shown = {}
  end
  for id in pairs(drawn) do
    if not now[id] then draw.remove(id) end
  end
  drawn = now
end

timer.every(1, refresh)
events.on("zone_change", function()
  floors, shown = {}, {}
  refresh()
end)
events.on("settings_changed", refresh)
