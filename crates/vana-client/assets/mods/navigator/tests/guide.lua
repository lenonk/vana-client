nav = nil -- also exercise the standalone Lua fallback without a live native world.
local Guide = require("guide")
local me = { zone=232, pos={x=0, y=0, z=0} }
local line = { name="z6g0xxxx", centre={x=10, y=0, z=0}, size={x=1,y=4,z=8},
               corners={{x=9.5,z=-4},{x=10.5,z=-4},{x=10.5,z=4},{x=9.5,z=4}} }
game.zone_lines = function() return {line} end
game.floor = function(x,z) if math.abs(x)<24 and math.abs(z)<24 then return 0 end end
game.raycast = function() end
local guide = Guide.new({zone=102, x=-8, z=0})
local function step()
  for _=1,100 do
    local view = guide:update(me)
    if view.status ~= "Finding path" then return view end
  end
  error("planner did not finish")
end
local view = step()
assert(view.point.x > 0 and view.distance < 11 and view.distance > 8)
assert(view.zones[2] == 231 and view.zones[4] == 102)
me.zone = 231
line.name = "z6f2xxxx"
view = step()
assert(view.zones[2] == 100 and view.point.x > 0)
me.zone = 100
line.name = "z2scxxxx"
assert(step().zones[2] == 102)
me.zone = 102
view = step()
assert(view.point.x < 0 and view.distance == 8)
me.pos.x = -8
assert(step().status == "Arrived")
me.zone = 999
view = step()
assert(not view.point and view.status == "No known exit")
