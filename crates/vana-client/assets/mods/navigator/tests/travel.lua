-- Exercise the same interface used by Directions and active guidance.
local Guide=require("guide")
local me={zone=240,pos={x=0,y=0,z=0}}
local pass,points,goal={8},nil,nil
game.key_items=function() return pass end
game.zone_lines=function() return {} end
game.floor=function(x,z,y) return y or 0 end
game.raycast=function() end
nav={home_points=function() return points end,step=function(start,goals)
  goal=goals[1]
  assert(goal.x and goal.z,"don't walk across the ocean")
  local d=math.sqrt((goal.x-start.x)^2+(goal.z-start.z)^2)
  local n=math.max(1,math.ceil(d/2))
  local path={}
  for i=0,n do
    local f=i/n
    path[i+1]={x=start.x+(goal.x-start.x)*f,y=start.y+(goal.y-start.y)*f,
               z=start.z+(goal.z-start.z)*f,remaining=d*(1-f)}
  end
  return true,path
end}
local function plan(mode,to)
  return Guide.new({zone=to,travel=mode}):update(me)
end
assert(plan("walk",246).status=="No known exit")
local ship=plan("ship",246)
assert(ship.zones and ship.zones.rides[1].label=="Airship" and ship.zones[2]==246)
assert(goal.x<210 and goal.z>125 and ship.zones.landing==246,"head to the public entrance first")
assert(plan("ship",236).zones[3]==236,"two flights via Jeuno")
pass={}
assert(plan("ship",246).status=="Airship Pass required")
assert(plan("crystal",246).status=="Checking Home Points")
points={{zone=240,x=42,y=0,z=12},{zone=246,x=10,y=0,z=12}}
local crystal=plan("crystal",245)
assert(goal.x==42 and crystal.zones[2]==246 and crystal.zones[3]==245)
assert(crystal.zones.rides[1].label=="Home Point")
points={}
assert(plan("crystal",246).status=="No registered pair")
me.zone=249
local ferry=plan("ship",248)
assert(ferry.zones[2]==248 and ferry.zones.rides[1].label=="Ferry")
assert(plan("ship",50).status=="Boarding Permit required")
pass={781}
assert(plan("ship",53).zones[3]==53)
-- Ship and crystal modes must never add a round trip after the final transfer.
me.zone=246
game.zone_lines=function()return {{name="z6u2",centre={x=9,y=0,z=1},size={y=5},corners={}}}end
local p={zone=245,travel="ship",landing=246}
local route=Guide.new(p):update(me)
assert(route.zones[2]==245 and not route.zones.rides and goal.x==9)
me.zone=225
assert(plan("ship",245).status=="In transit")

-- A blocked sample on the ticket counter is a local approach problem.
-- It must not discard the selected airship and substitute a walking trip.
me.zone=239
pass={8}
game.zone_lines=function()return {{name="z6n0",centre={x=10,y=0,z=1},size={y=5},corners={}}} end
local trip={zone=110,travel="ship"}
local g=Guide.new(trip)
local preview=g:update(me)
assert(preview.zones[2]==238 and preview.zones[3]==240 and preview.zones[4]==246)
assert(preview.zones.rides[3].label=="Airship" and preview.zones.landing==246)
trip.landing=preview.zones.landing
me.zone,me.pos=240,{x=-117.255,y=-9.874,z=208.127}
game.zone_lines=function() return {{name="z6o0"},{name="z6o2"},{name="z6o4"}} end
g=Guide.new(trip)
local original=nav.step
nav.reaches=function() return true end
nav.step=function() return true,nil end
local missing=g:update(me)
assert(missing.zones and missing.zones[2]==246 and missing.zones.rides[1].label=="Airship",
  "lost Windurst to Jeuno airship: "..tostring(missing.status))
assert(missing.status=="No path to airship gate" and not missing.trail)
local tries=0
nav.step=function(start,goals)
  tries=tries+1
  assert(#goals>1,"provide walkable approaches to the agent")
  return original(start,{goals[2]})
end
local still=g:update(me)
assert(tries==0 and still.status==missing.status,"do not run a fresh search every frame")
me.pos.x=me.pos.x+6
local resumed=g:update(me)
assert(tries==1 and resumed.zones[2]==246 and resumed.path)
me.pos=resumed.path[#resumed.path]
assert(g:update(me).status=="Enter departures")
nav.step=original
me.pos={x=206.7,y=-5.6,z=125.2}
assert(g:update(me).point and goal.x>219 and goal.z>110,"guide to the agent after entering")
me.pos=goal
assert(g:update(me).status=="Get ticket")
me.pos={x=222.1,y=-6.2,z=110}
assert(g:update(me).point and goal.z<80,"guide to the dock after the gate")
me.pos=goal
assert(g:update(me).status=="Board Airship")
-- Walking onto the deck changes the interior before the port zone changes.
local interior=416
nav.sub_area=function() return interior end
me.pos={x=242.281,y=-3.522,z=61.994}
assert(g:update(me).status=="Ride Airship","don't send a boarded passenger back to the Windurst dock")
me.zone=225
nav.step=function() error("walking search aboard an airship") end
for i=1,20 do
  local v=g:update(me)
  assert(v.status=="In transit" and not v.trail and not v.point and not g.search)
end
me.zone,me.pos=246,{x=16,y=12,z=-117}
game.zone_lines=function() return {{name="z6u2",centre={x=10,y=0,z=1},size={y=5},corners={}}} end
nav.step=original
interior=nil
local landed=g:update(me)
assert(landed.point and goal.z< -58,"guide to arrivals after disembarking")
me.pos={x=-13,y=8,z=-56}
assert(g:update(me).point and goal.z> -42 and goal.z< -38)
me.pos={x=-13,y=8,z=-36}
landed=g:update(me)
assert(goal.x==10 and landed.point,"resume the walking exit")
assert(landed.zones[2]==245 and landed.zones[3]==110 and not landed.zones.rides)

do
  local dock={x=16,y=12,z=-117}
  local here={zone=246,pos=dock}
  local returnTrip={zone=241,travel="ship",landing=240}
  local flight=Guide.new(returnTrip)
  for _,other in ipairs({472,474,475,477}) do
    interior=other
    assert(flight:update(here).status=="Board Airship","only the selected service counts")
  end
  local floor=game.floor
  here.pos={x=-6,y=10.45,z=-117}
  game.floor=function() return nil end
  nav.step=function() error("no walking back from a docked airship") end
  interior=476
  for _,guide in ipairs({flight,Guide.new(returnTrip)}) do
    local aboard=guide:update(here)
    assert(aboard.status=="Ride Airship" and aboard.at_stop and aboard.zones[2]==240)
    assert(not (aboard.path or aboard.trail or aboard.point or aboard.next_turn or guide.search))
  end
  game.floor,nav.step=floor,original
  here.pos,interior=dock,nil
  assert(flight:update(here).status=="Board Airship","stepping off before departure restores boarding")
  nav.sub_area=nil
end

-- New walking destinations behind a gate need the public exit, including
-- when the original airship trip has been replaced or was never started.
game.zone_lines=function() return {{name="z6u4",centre={x=-157,y=10,z=100},size={y=5},corners={}},
  {name="z6u2",centre={x=-151,y=-6,z=-22},size={y=5},corners={}}} end
me.zone,me.pos=246,{x=16,y=12,z=-117}
local tower=Guide.new({zone=184})
local v=tower:update(me)
assert(v.zones[2]==126 and v.zones[3]==184 and v.zones.stop,"leave Jeuno gate before Qufim")
assert(v.point and goal.z< -38)
me.zone=225
assert(tower:update(me).status=="In transit" and not tower.search)
game.zone_lines=function() return {{name="z6o0",centre={x=-245,y=-10,z=200},size={y=5},corners={}}} end
me.zone,me.pos=240,{x=229,y=-2.5,z=75}
for _,zone in ipairs({146,139,144,206,184}) do
  local field=Guide.new({zone=zone})
  local route=field:update(me)
  assert(route.zones and route.zones.stop and route.point,"gate exit before destination "..zone)
  assert(goal.x>209 and goal.z<101 and goal.z>95)
end
local walk=Guide.new({zone=146})
me.pos={x=208,y=-6,z=101}
assert(walk:update(me).point and goal.x<198 and goal.z>110)
me.pos={x=192,y=-6,z=117}
assert(walk:update(me).point and goal.x<0)

-- Don't leave Jeuno and circle back to an adjacent district on search failure.
me.zone,me.pos=246,{x=-13,y=8,z=-36}
game.zone_lines=function() return {{name="z6u2",centre={x=-151,y=-6,z=-22},size={y=5},corners={}},
  {name="z6u0",centre={x=55,y=-4,z=0},size={y=6},corners={}}} end
local lower=Guide.new({zone=245})
nav.step=function()return true,nil end
local stalled=lower:update(me)
assert(stalled.zones and stalled.zones[2]==245 and not stalled.zones[3],"keep the direct Lower Jeuno exit")
nav.step=original
me.pos.z=-29
assert(lower:update(me).point and goal.x== -151)
