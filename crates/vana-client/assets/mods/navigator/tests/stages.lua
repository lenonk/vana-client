-- The itinerary is known up front. Each search belongs to one confirmed zone.
local Guide=require("guide")
local pointer=require("pointer")
local me={zone=117,pos={x=0,y=0,z=0}}
local legs={}
local ground=true
game.floor=function() if ground then return 0 end end
game.zone_lines=function()
  local dest=me.zone==117 and "z390" or "z380"
  return {{name=dest,centre={x=15,y=0,z=0},size={x=1,y=8,z=4},corners={}}}
end
game.raycast=function() end
nav={step=function(start,goals)
  assert(start and goals)
  legs[#legs+1]=me.zone
  return true,{{x=0,y=0,z=0,remaining=15},{x=2,y=0,z=0,remaining=13},{x=5,y=0,z=0,remaining=10},{x=15,y=0,z=0,remaining=0}}
end}
local g=Guide.new({zone=241})
local v=g:update(me)
assert(table.concat(v.zones,",")=="117,116,241" and #legs==1)
assert(v.trail and #v.trail>=2,"no visible ground trail")
local shapes={}
draw.tri=function(id,s) shapes[id]=s end
draw.clear=function() shapes={} end
draw.remove=function(id) shapes[id]=nil end
draw.to_screen=function(p) return {x=100,y=100,on_screen=true} end
game.camera=function() return {eye={x=0,y=-2,z=-4},look={x=0,y=0,z=0}} end
hud.text=function() end
hud.bubble,hud.rect,hud.tri,hud.image=hud.text,hud.text,hud.text,hud.text
hud.remove=function() end
local function paint()
  pointer.show(me,{zone=241},v,tostring,{width=800,height=400},1)
end
paint()
-- Triangles are now ordered by depth, so identify the tip from the mesh.
local function check_arrow()
  local lo,hi,tip,top,bottom=math.huge,-math.huge,nil,math.huge,-math.huge
  for id,t in pairs(shapes) do
    if id:match("^arrow") then
      for _,p in ipairs({t.a,t.b,t.c}) do
        if p.x>hi then hi,tip=p.x,p end
        lo,top,bottom=math.min(lo,p.x),math.min(top,p.y),math.max(bottom,p.y)
      end
    end
  end
  assert(tip and hi-me.pos.x>me.pos.x-lo and tip.z==me.pos.z,"tip must face the exit")
  assert(bottom-top>0.15 and bottom-top<0.4,"shallow solid arrow")
end
check_arrow()
game.camera=function() return {eye={x=0,y=-2,z=4}} end
paint()
check_arrow()
assert(shapes.trail1 and math.abs(shapes.trail1.a.y)<0.2)
me.zone=116
ground=false
v=g:update(me)
paint()
assert(#legs==1 and not next(shapes),"stale trail during loading")
ground=true
g.retry=0
v=g:update(me)
assert(#legs==2 and legs[2]==116 and v.zones[2]==241)
me.zone=241
v=g:update(me)
assert(v.status=="Arrived" and not v.trail and #legs==2)
-- Follow the slope of the ground and stop drawing where the floor disappears.
game.floor=function(x) if x<3 then return -x/2 end end
v={trail={{x=5,y=-2.5,z=0}},status="Test"}
paint()
assert(shapes.trail1 and not shapes.arrow1)
local far=0
for _,tri in pairs(shapes) do
  for _,p in ipairs({tri.a,tri.b,tri.c}) do
    assert(math.abs(p.y+p.x/2+0.08)<0.001,"trail floats above slope")
    far=math.max(far,p.x)
  end
end
assert(far>2 and far<3,"trail bridges missing ground")
