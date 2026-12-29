nav = nil -- also exercise the standalone Lua fallback without a live native world.
local walk = require("walk")
-- A wall spanning z=-3..3 cuts the direct line to the pin.
local function wall(a, b)
  if (a.x - 5) * (b.x - 5) < 0 then
    local z = a.z + (5 - a.x) / (b.x - a.x) * (b.z - a.z)
    if math.abs(z) <= 3 then return {} end
  end
end
local start = { x = 0, y = 0, z = 0 }
local goal = { x = 10, y = 0, z = 0 }
game.raycast = wall
game.floor = function(x, z)
  if x >= -4 and x <= 16 and math.abs(z) < 9 then return 0 end
end

-- Both full routes and returns can yield when the one-millisecond work slice expires.
local function finish(next_slice)
  for i = 1, 2000 do
    local done, route = next_slice()
    if done then return route end
  end
  error("search never stopped")
end

local function solve(to)
  return finish(walk.search(start, { to }))
end

local path = assert(solve(goal))
assert(path[1].remaining > 10)
for i = 2, #path do
  assert(not wall(path[i - 1], path[i]), "walk crosses wall")
  assert(path[i].remaining < path[i - 1].remaining)
end
assert(path[#path].x == 10 and path[#path].z == 0)
assert(not solve({x=10, z=0, y=-20}), "wrong floor")
game.raycast = function() end
assert(math.abs(solve(goal)[1].remaining - 10) < 0.01)
game.floor = function(x, z)
  if x >= -4 and x <= 16 and math.abs(z) < 9 and math.abs(x - 5) > 0.9 then return 0 end
end
assert(not solve(goal), "missing ground between nodes")

-- Completion cost matters even if two candidates lie within the goal radius.
game.floor=function() return 0 end
local near,far={x=1,y=0,z=0},{x=3,y=0,z=0}
for _,goals in ipairs({{far,near},{near,far}}) do
  local shortest=assert(finish(walk.search(start,goals,true)))
  assert(shortest[#shortest].x==1,"choose the shortest checked return, independent of goal order")
end
