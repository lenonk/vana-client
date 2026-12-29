-- A short step straddling the closest-node boundary used to swing the arrow 45 degrees.
local Guide = require("guide")
local me = {zone=117,pos={x=0.99,y=0,z=0}}
local pin = {zone=117,x=4,z=13}
local path = {}
for i,p in ipairs({{0,0},{2,0},{4,0},{4,3},{4,5},{4,9},{4,13}}) do
  path[i] = {x=p[1], y=0, z=p[2], remaining=17-p[1]-p[2]}
end
local starts = 0
game.floor = function() return 0 end
game.zone_lines = function() return {} end
nav = {
  step=function() starts=starts+1 return true,path end,
  reaches=function(a,b) return (a.x-b.x)^2+(a.z-b.z)^2 <= 36 end
}
local g = Guide.new(pin)
local a = g:update(me)
me.pos.x = 1.01
local b = g:update(me)
assert(a.point.x>1 and math.abs(a.point.z)<0.01, "face along the trail to the corner, not through the wall")
assert(b.point.x>1.01 and math.abs(b.point.z)<0.01, "bearing must not jump at a closest-node boundary")
assert(a.trail[1].z==0 and b.trail[1].z==0, "the visible connector must lead to the corner")
assert(b.path==path and starts==1)
assert(b.turns[1].label=="Turn left" and b.turns[1].remaining==13)
assert(b.next_turn==b.turns[1])
me.pos = {x=1.1,y=0,z=-4.4}
local c = g:update(me)
assert(c.point.x>me.pos.x and c.point.z>me.pos.z and c.point.z<=0.01 and starts==1 and c.trail,
    "a reachable connector points to the next corner, preserving the leg")

-- Outside direct reach, only search as far as a local join. Retain the tail, including its distances.
local target
nav.step=function(start,goals)
  if start then target=goals[1] return false end
  return true,{{x=1,y=0,z=-8,remaining=11},{x=2,y=0,z=-4,remaining=6},
    {x=target.x,y=target.y,z=target.z,remaining=0}}
end
me.pos={x=1,y=0,z=-8}
assert(g:update(me).status=="Rejoining route")
assert(not g:update(me).point and target~=path[#path],"no direct arrow through terrain while repairing")
local fixed=g:update(me)
assert(fixed.path[#fixed.path]==path[#path] and fixed.distance>pin.z)

-- A closed, opaque marker at different camera angles, with separate trail and arrow switches.
local pointer=require("pointer")
local tris={}
draw.tri=function(id,t) tris[id]=t end
draw.clear=function() tris={} end
draw.remove=function(id) tris[id]=nil end
draw.to_screen=function() end
local eye={x=4,y=-4,z=-12}
game.camera=function()return {eye=eye}end
local hud_items={}
hud.text=function(id,item) hud_items[id]=item end
hud.bubble,hud.rect,hud.tri=hud.text,hud.text,hud.text
local loads=0
hud.image=function(id,item) loads=loads+1 hud.text(id,item) end
local function check_accent()
  local card,accent=hud_items.turnCard,assert(hud_items.turnAccent,"missing turn card accent")
  assert(accent.path=="accent.png" and accent.layer>card.layer and accent.layer<hud_items.ahead.layer)
  assert(accent.y==card.y and accent.x==card.x+card.round and accent.w==card.w-2*card.round)
end
hud.remove=function(id) hud_items[id]=nil end
pointer.show(me,pin,b,tostring,{width=800,height=400},1,"both")
assert(hud_items.maneuver and hud_items.maneuver.text:find("Turn left"))
check_accent()
assert(not hud_items.zoneStrip,"a local pin needs no zone list")
local function paint(v)
  pointer.show(me,pin,v,tostring,{width=800,height=400},1,"both")
  check_accent()
end
paint({distance=20,zones={117,116,241},point=b.point,next_turn={label="Turn right",remaining=15}})
assert(hud_items.turnCard and hud_items.maneuver.text=="Turn right" and hud_items.ahead.text=="5 yalms ahead")
assert(hud_items.zoneStrip and hud_items.zoneStrip.text=="116 > 241")
assert(hud_items.zoneStrip.y<hud_items.distanceCard.y+hud_items.distanceCard.h,"keep the zones in the distance card")
paint({distance=15,point=b.point})
assert(not hud_items.zoneStrip,"clear the strip on the final leg")
assert(hud_items.turnCard and hud_items.maneuver.text=="Continue to" and hud_items.continueTo and not hud_items.turnMarkd1,
  "keep the card after the final turn and clear the old turn symbol")
paint(b)
assert(hud_items.maneuver.text=="Turn left" and hud_items.turnMarkd1 and not hud_items.continueTo)
local old_line=hud_items.distance.text
for i=1,12 do
  pointer.show(me,pin,{leg=path,zones=b.zones,first=1,status="Rejoining route"},tostring,{width=800,height=400},1,"both")
  assert(tris.arrow1 and tris.trail1 and hud_items.maneuver and hud_items.distance.text==old_line,
    "keep the arrow, checked trail and turn card through a pending repair")
end
pointer.show(me,pin,{leg=path,zones=b.zones,first=1,status="No safe return found"},tostring,{width=800,height=400},1,"both")
assert(not tris.arrow1 and not tris.trail1 and not hud_items.maneuver,"drop stale directions when a repair fails")
assert(hud_items.turnCard and hud_items.turnStatus and not hud_items.turnMarka1,
  "failed repairs leave a status card without a stale arrow")
check_accent()
assert(loads==1,"reuse the accent between frames and turns")
pointer.clear()
assert(not hud_items.turnAccent)
assert(not hud_items.maneuver and not hud_items.turnCard and not hud_items.turnStatus)
local function show(mode)
  pointer.show(me,pin,fixed,tostring,{width=800,height=400},1,mode)
end
show("arrow")
assert(not tris.trail1 and tris.arrow1)
local function key(p) return ("%.5f,%.5f,%.5f"):format(p.x,p.y,p.z) end
local function closed()
  local edges={}
  for _,t in pairs(tris) do
    assert(t.colour[4]==255)
    local v={key(t.a),key(t.b),key(t.c),key(t.a)}
    for i=1,3 do
      local x,y=v[i],v[i+1]
      local k=x<y and x..":"..y or y..":"..x
      edges[k]=(edges[k] or 0)+1
    end
  end
  for _,n in pairs(edges) do assert(n==2,"open arrow edge") end
end
closed()
eye.y=5
show("arrow")
closed()
show("trail")
assert(tris.trail1 and not tris.arrow1)
show("both")
assert(tris.trail1 and tris.arrow1)

-- A bend changes the bearing when we reach it, independent of camera rotation.
me.pos={x=0,y=0,z=0}
nav.step=function() return true,path end
local corner=Guide.new(pin)
for tick=0,10 do
  me.pos.x=tick*0.24
  local step=corner:update(me)
  assert(step.point.x>me.pos.x and math.abs(step.point.z)<0.01)
end
me.pos={x=4,y=0,z=0.1}
local after=corner:update(me)
assert(after.point.z>me.pos.z and math.abs(after.point.x-4)<0.01)

-- The mean along a shallow bend can differ from the first segment. If collision
-- rejects that bearing the arrow must go back to the visible connector.
local curve={{x=0,y=0,z=0,remaining=9},{x=4,y=0,z=0,remaining=5},{x=8,y=0,z=3,remaining=0}}
nav.step=function()return true,curve end
me.pos={x=0,y=0,z=0}
local gentle=Guide.new({zone=117,x=8,z=3})
local lead=gentle:update(me)
assert(lead.point.x>4 and lead.point.z>0 and lead.point.z<3)
nav.reaches=function(a,b)return b.z==0 end
assert(gentle:update(me).point==curve[2],"do not average through a wall")
