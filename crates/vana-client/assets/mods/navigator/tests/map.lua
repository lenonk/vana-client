nav = nil -- also exercise the standalone Lua fallback without a live native world.
local me = { zone=100, pos={x=3,y=0,z=2} }
local map = {kind="map", owned=true, zone=100, number=1, origin={x=-240,y=-270},px_per_unit=2}
local ui, clicks, handlers, rpc = {}, {}, {}, {}
local heading = 1
game.player = function() return me end
game.info = function() return {} end
game.zone_lines = function() return {} end
game.floor = function() return 0 end
game.raycast = function() end
game.camera = function() return {eye={x=0,z=-heading},look={x=0,z=0}} end
game.map = function() return map end
game.map_pos = function(x,z) return x*2+240,270-z*2 end
res.zone = function(id) if id == 100 then return "West Ronfaure" end end
events.on = function(name, fn) handlers[name]=fn end
commands.register = function(name, fn) handlers[name]=fn end
mods.provide = function(name, fn) rpc[name]=fn end
draw.to_screen = function(p) assert(p.y<0) return {x=400,y=150,on_screen=true} end
local screen={width=800,height=400,ui_scale=1}
hud.screen = function() return screen end
hud.text = function(id,spec) ui[id]=spec end
hud.map = hud.text
hud.image = hud.text
hud.set = function(id,fields)
  local item=assert(ui[id],id)
  assert(not fields.path,"moving a card should not reload its PNG")
  for k,v in pairs(fields) do item[k]=v end
end
hud.bubble,hud.rect,hud.tri=hud.text,hud.text,hud.text
hud.remove = function(id) ui[id], clicks[id] = nil,nil end
hud.clear = function() ui,clicks = {},{} end
hud.on = function(id,fn) clicks[id]=fn end
hud.bounds = function(id) return ui[id] end
input = { on_touch = function(fn) handlers.touch=fn end }
chat.add = function() end
storage = {character={},account={}}
local shapes={}
draw.clear=function() shapes={} end
draw.tri=function(id,s) shapes[id]=s end
local function frame() handlers.frame(0.2) end
local function tap(id, x, y)
  assert(clicks[id], id)(id, {kind="click", button="left",x=x,y=y})
  frame()
end
load(TEST.source("init.lua"), "@init.lua")()
frame()
local function touch(id,kind,x,y,blocked)
  return handlers.touch({id=id,kind=kind,x=x,y=y,blocked=blocked})
end
local gps = assert(ui.gps)
assert(not ui.gpsLabel and ui.mapIcon and ui.mapIcon.path=="map.png","use the folded map icon")
local x,y = gps.x+10,gps.y+10
assert(not touch(1,"start",x,y,true))
assert(not touch(1,"start",10,200))
assert(touch(2,"start",x,y))
touch(2,"cancel",x,y,true)
frame()
assert(not ui.map)
assert(touch(3,"start",x,y))
touch(3,"end",x,y,true)
frame()
local box = assert(ui.map)
assert(box.h>=395 and box.w>=510 and box.y>=0 and box.y+box.h<=400, "use the whole left pane")
assert(ui.brand.text=="Navigator" and ui.brand.size*14>=17, "scale title with the split panel")
assert(ui.compass and ui.here and ui.location and ui.mapHint,"preview map labels and location dot")
me.heading=0
frame()
assert(ui.heading and ui.heading.x1>0 and math.abs(ui.heading.y1)<0.01,"heading points east")
me.heading=math.pi/2
frame()
assert(ui.heading.y1>0 and math.abs(ui.heading.x1)<0.01,"turn south without moving")
assert(math.abs(ui.heading.x-ui.location.x-ui.location.w/2)<0.01,"keep the location dot")
do
  local previous=ui.location
  ui.heading,ui.headingEdge=nil,nil
  nav={player_marker=function(spec) ui.location=spec end}
  me.heading=0
  frame()
  local first=ui.location
  assert(first.heading==0 and not ui.heading and not ui.headingEdge,"use the shared Android marker")
  assert(math.abs(first.x-previous.x-previous.w/2)<0.01 and math.abs(first.radius-previous.w/2)<0.01)
  assert(first.width<=box.w+1 and first.height<=screen.height+1,"clip the cone to the map")
  me.heading=-math.pi/2
  frame()
  assert(ui.location.heading==me.heading and ui.location.x==first.x and ui.location.y==first.y)
  me.heading=nil
  frame()
  assert(ui.location and ui.location.heading==nil,"no assumed direction without a heading")
  nav=nil
  me.heading=math.pi/2
  frame()
end
local mx,my = box.x+box.w*266/512,box.y+box.h/2
assert(touch(4,"start",mx,my))
touch(4,"end",mx,my,true)
frame()
tap("directions")
for _=1,10 do frame() end
assert(ui.route1 and ui.start and not next(shapes) and not storage.character.destination)
assert(ui.travelWalk and ui.travelShip and not ui.travelCrystal and ui.travelChocobo,"Crystal hidden without home_points")
nav={home_points=function() return {} end}
tap("travelShip")
for _=1,10 do frame() end
assert(ui.travelWalk and ui.travelShip and ui.travelCrystal and ui.travelChocobo,"Directions needs Chocobo")
assert(ui.travelChocoboIcon.path=="chocobo.png" and ui.estimate.text:find("10 yalms"))
assert(ui.travelChocobo.x+ui.travelChocobo.w<=ui.travelCrystal.x)
assert(ui.estimate.y>ui.travelChocobo.y+ui.travelChocobo.h and ui.estimate.y<ui.step1.y)
nav={travel_speeds=function() return 5,10 end}
tap("travelChocobo")
for _=1,40 do if ui.start then break end frame() end
assert(ui.estimate.text:find("1s") and ui.estimate.text:find("10 yalms") and not storage.character.destination)
nav=nil
tap("travelShip")
for _=1,40 do if ui.start then break end frame() end
assert(ui.travelShipIcon and ui.start and not storage.character.destination)
tap("travelWalk")
for _=1,40 do if ui.steps then break end frame() end
tap("steps")
assert(ui.step1 and ui.step1.text:find("Arrive"))
tap("modeTrail")
tap("compass")
local before_close=ui.map.span
tap("close")
assert(not storage.character.destination and not ui.panel)
tap("gps")
assert(ui.brand.text=="Steps" and ui.route1 and ui.startLabel.text=="Start" and ui.map.span==before_close,
  "closing a preview restores steps, zoom and mode without starting it")
tap("compass")
tap("back")
assert(ui.brand.text=="Directions" and not storage.character.destination)
tap("start")
for _=1,10 do frame() end
assert(shapes.trail1 and not shapes.arrow1 and storage.character.guidance=="trail")
assert(ui.turnCard and ui.maneuver.text=="Continue to" and ui.continueTo.text=="Map pin" and ui.ahead.text=="10 yalms to pin" and not ui.zoneStrip,
  "a straight leg still needs a draggable guidance card")
tap("gps")
assert(ui.route1 and ui.brand.text=="Directions" and ui.startLabel.text=="Resume" and ui.stop,
  "reopen the active route in trail mode with Directions")
assert(ui.accent and ui.accent.path=="accent.png","use the cyan and violet accent on the map")
tap("back")
assert(ui.brand.text=="Navigator" and ui.route1 and ui.directions and not ui.start)
tap("close")
tap("gps")
assert(ui.directions and not ui.start,"Back deliberately leaves Directions for the map")
tap("directions")
tap("modeBoth")
tap("start")
frame()
local dest = assert(storage.character.destination)
assert(dest.x==13 and dest.z==2 and dest.map==1 and dest.zone==100)
local function points_east()
  local lo,hi=math.huge,-math.huge
  for id,t in pairs(shapes) do
    if id:match("^arrow") then
      for _,p in ipairs({t.a,t.b,t.c}) do lo,hi=math.min(lo,p.x),math.max(hi,p.x) end
    end
  end
  return hi>me.pos.x and hi-me.pos.x>me.pos.x-lo
end
assert(ui.distance.text:find("10 y") and points_east())
heading=-1
frame()
assert(points_east(),"world arrow stays fixed when the camera turns")
tap("gps")
tap("selected")
assert(ui.move and ui.rename and ui.remove)
assert(ui.route1,"selecting the active pin retains the line")
-- An active pin moves immediately. Undo restores the original location.
tap("move")
tap("map",mx+10,my)
assert(storage.character.destination.x>13 and ui.cancelLabel.text=="Undo")
for i=1,15 do
  if ui.route1 then break end
  assert(ui.activeRoute1, "the old line stays visible while waiting for the new route")
  frame()
end
assert(ui.route1 and not ui.activeRoute1)
tap("cancel")
assert(storage.character.destination.x==13)
tap("selected")
tap("move")
tap("map",mx+10,my)
tap("directions")
for _=1,10 do frame() end
tap("start")
assert(storage.character.destination.x>13 and #storage.character.pins==1)
dest=storage.character.destination
me.pos.x=dest.x-2
frame()
assert(ui.arrival and ui.delete and ui.keep)
me.pos.x=dest.x-9
frame()
assert(not ui.arrival and storage.character.destination)
me.pos.x=dest.x-2
frame()
tap("keep")
frame()
assert(not ui.arrival and storage.character.destination)
assert(ui.turnCard and ui.stops,"keeping the pin restores guidance near the destination")
me.pos.x=3
frame()
me.pos.x=dest.x
frame()
tap("delete")
assert(not storage.character.destination and #storage.character.pins==0 and not next(shapes))
-- Confirmed edits from the Android picker affect the active pin only.
me.pos.x=3
local result
nav={picker=function(z,n,label) assert(label) return true end,
     choice=function() if result then result=false return 0,"Camp" end end}
tap("gps")
tap("map",mx,my)
tap("directions")
for _=1,10 do frame() end
tap("start")
tap("gps")
tap("selected")
tap("rename")
result=true
frame()
assert(storage.character.destination.label=="Camp")
tap("selected")
tap("remove")
tap("confirm")
assert(not storage.character.destination and #storage.character.pins==0)
nav=nil
handlers.gps("save","Home")
handlers.gps("clear")
frame()
assert(not next(shapes) and not storage.character.destination)
me.zone=231
load(TEST.source("init.lua"), "@init.lua")()
frame()
handlers.gps("go","Home")
frame()
assert(storage.character.destination.zone==100 and not next(shapes))
handlers.gps("pins")
frame()
tap("del1")
tap("del1")
assert(not storage.character.destination and #storage.character.pins==0, "deleting an active saved pin stops guidance")
assert(not rpc.destination({zone=100, x=1}), "missing z")
assert(rpc.destination({zone=100, x=1, z=2, label="Next NPC"}))
assert(storage.character.destination.label=="Next NPC")
map.kind, map.owned, me.zone = "not_owned", false, 100
handlers.zone_change()
frame()
tap("gps")
assert(not ui.map and not clicks.map)

-- Exercise the Android picker and a staged cross-zone preview on sample terrain.
me.zone=117
me.pos={x=0,y=0,z=0}
map.owned,map.kind,map.zone=true,"map",117
res.zone=function(id) return ({[117]="Tahrongi Canyon",[116]="East Sarutabaruta",[241]="Windurst Woods"})[id] end
game.zone_lines=function()
  return {{name="z390xxxx",centre={x=15,y=0,z=0},size={x=1,y=8,z=4},corners={}}}
end
local searches=0
local footSpeed=5
nav={picker=function()return true end,choice=function()return 241,"Windurst Woods" end,
  travel_speeds=function() return footSpeed,10 end,
  step=function(start,goals)
    searches=searches+1
    return true,{{x=0,y=0,z=0,remaining=15},{x=2,y=0,z=0,remaining=13},{x=5,y=0,z=0,remaining=10},{x=15,y=0,z=0,remaining=0}}
  end,
  reaches=function(a,b) return math.abs(a.x-b.x)<=6 end}
handlers.zone_change()
frame()
tap("gps")
tap("compass")
assert(ui.map.span>512,"show the full map page")
tap("compass")
assert(ui.map.span==512)
tap("zones")
assert(ui.directions and ui.label.text=="Windurst Woods")
tap("directions")
assert(ui.brand.text=="Directions" and ui.sub1.text:find("15 yalms to East Sarutabaruta"))
assert(ui.estimate.text:find("trip") and not ui.estimate.text:find("15 yalms"),"include later walking legs")
local walking=ui.estimate.text
tap("travelChocobo")
assert(ui.estimate.text~=walking and searches==1,"compare mounted time without rerouting")
tap("travelWalk")
assert(ui.estimate.text==walking and searches==1,"restore the walking estimate immediately")
footSpeed=4
frame()
assert(ui.estimate.text~=walking and searches==1,"refresh after a server speed change while still")
footSpeed=5
frame()
assert(ui.step2.text:find("East Sarutabaruta") and ui.step3.text:find("Windurst Woods"))
assert(not next(shapes) and ui.route1)
tap("steps")
assert(ui.step2.text:find("Windurst Woods"))
tap("modeArrow")
tap("start")
assert(searches==1 and storage.character.destination.zone==241)
assert(shapes.arrow1 and not shapes.trail1)
assert(ui.route and ui["end"] and ui.stops)
assert(ui.stops.text:find("~") and ui.stops.text:find(" y"),"show time and distance while guiding")
assert(ui.turnCard and ui.distance.text:find("Tahrongi Canyon") and clicks.turnCard)
assert(ui.zoneStrip and ui.zoneStrip.text=="East Sarutabaruta > Windurst Woods" and not clicks.zoneStrip)
assert(ui.maneuver.text=="Continue to" and ui.continueTo.text=="East Sarutabaruta")
assert(ui.turnCard.x>screen.width*0.1125+38*screen.height/400,"default card clears the shoulder controls")
assert(ui.turnCard.x+ui.turnCard.w<ui.distanceCard.x,"keep zones clear of the default maneuver card")
assert(ui.distanceCard.x+ui.distanceCard.w<screen.width*0.73-73*screen.height/400,"keep the default minimap clear")
assert(ui.ahead.text=="15 yalms to exit" and ui.distanceCard.h<=56*screen.height/540)
-- One read-only line under the arrow. Omit exactly the number of later stops shown by +N.
local function long_route(hops)
  require("panel").guidance(screen,1,{zones=hops,distance=22},
    "arrow",400,100,"116","117",tostring)
  return ui.zoneStrip.text
end
assert(long_route({117,116,115,114,113,112,111,241,242})=="116 > 115 > 114 > +5")
assert(long_route({117,116,115,114,113})=="116 > 115 > 114 > +1")
assert(long_route({117,116})=="116")
frame()
assert(ui.zoneStrip.text=="East Sarutabaruta > Windurst Woods")
local request=true
nav.drawer=function(available)
  local open=request
  request=false
  return open and available
end
frame()
assert(ui.map and ui.route1 and ui.startLabel.text=="Resume" and ui.stop and not next(shapes),
  "drawer restores active directions even in arrow mode")
assert(ui.brand.text=="Directions" and searches==1,"active guidance always reopens on Directions")
tap("steps")
assert(ui.brand.text=="Steps" and ui.step2.text:find("Windurst Woods") and searches==1)
tap("back")
assert(ui.brand.text=="Directions")
local start_x=ui.route1.x
me.pos.x=3
frame()
assert(ui.route1.x>start_x and math.abs(ui.route1.x-ui.location.x-ui.location.w/2)<0.01,"line follows movement on the open map")
tap("compass")
assert(ui.route1 and searches==1,"changing the map scale retains the leg")
tap("close")
nav.drawer=nil
frame()
assert(shapes.arrow1 and searches==1)
for _,kind in ipairs({"menu_open","chat_open","event"}) do
  game.info=function() return {[kind]=true} end
  frame()
  assert(not next(shapes))
  game.info=function() return {} end
  frame()
  assert(shapes.arrow1 and searches==1,"hiding the HUD must not calculate a new leg")
end
handlers.gps()
frame()
assert(ui.route1 and searches==1 and ui.brand.text=="Directions" and ui.map.span>512,
  "reopening after a menu retains the leg and zoom")
tap("steps")
handlers.gps()
frame()
assert(ui.route and not ui.map)
handlers.gps()
frame()
assert(ui.brand.text=="Directions" and ui.startLabel.text=="Resume" and searches==1)
game.info=function() return {menu_open=true} end
frame()
game.info=function() return {} end
frame()
assert(ui.route and not ui.map)
tap("gps")
assert(ui.brand.text=="Directions" and ui.map.span>512 and searches==1)
tap("compass")
tap("close")
tap("route")
assert(ui.start and ui.steps and searches==1)
tap("back")
tap("close")
tap("gps")
tap("map",mx,my)
assert(ui.pinDot and ui.directions and not ui.route1)
assert(ui.activeRoute1,"a draft keeps the existing route in the background")
local tx,ty=ui.pinDot.x+ui.pinDot.w/2,ui.pinDot.y+ui.pinDot.h/2
assert(touch(7,"start",tx,ty))
assert(touch(7,"move",tx+31,ty+35))
me.pos.x=5
frame()
assert(touch(7,"end",tx+31,ty+35))
frame()
assert(math.abs(ui.pinDot.x+ui.pinDot.w/2-tx-31)<0.01, "drop at the exact target")
tap("cancel")
assert(storage.character.destination.zone==241 and not ui.pinDot)
assert(ui.route1 and not ui.activeRoute1 and searches==1)
tap("close")
assert(shapes.arrow1)
tap("gps")
tap("map",mx,my)
tap("directions")
tap("close")
assert(searches==2 and shapes.arrow1, "cancelling a new preview restores the original active leg")
tap("gps")
assert(ui.route1 and searches==2 and ui.startLabel.text=="Resume" and storage.character.destination.zone==241,
  "the active route takes precedence over a different unstarted preview")
assert(ui.startLabel.text=="Resume" and searches==2)
me.zone,map.zone=116,116
game.zone_lines=function()
  return {{name="z380xxxx",centre={x=15,y=0,z=0},size={x=1,y=8,z=4},corners={}}}
end
handlers.zone_change()
handlers.gps()
frame()
assert(ui.route1 and ui.here.text=="East Sarutabaruta" and ui.startLabel.text=="Resume" and searches==3,"the next zone gets its own leg")
tap("stop")
assert(not storage.character.destination and not next(shapes))
assert(ui.brand and ui.brand.text=="Navigator" and ui.find and ui.pins and not ui.route1,
  "End inside Directions should leave the destination search ready without reopening Navigator")
tap("map",ui.map.x+ui.map.w/2,ui.map.y+ui.map.h/2)
assert(ui.cancel and not storage.character.destination,"drop a new pin immediately after ending guidance")
tap("close")

tap("gps")
assert(not ui.route1 and not ui.activeRoute1 and ui.brand.text=="Navigator" and not ui.start,
  "ending guidance clears the map and the saved Directions page")
tap("close")

-- A high-DPI screen must give Classic and Modern the same physical label sizes.
screen={width=2340,height=1080,ui_scale=1.25,text_em=17.5}
frame()
tap("gps")
local titleHeight=ui.brand.size*screen.text_em
assert(math.abs(titleHeight-50)<0.01 and ui.map.w==1584 and ui.map.h==1080)
screen.ui_scale,screen.text_em=2.5,40
frame()
assert(math.abs(ui.brand.size*screen.text_em-titleHeight)<0.01)
assert(ui.panel.x+ui.panel.w==screen.width and ui.panel.h==screen.height)

-- The native drawer replaces only the launcher. Open once and return to an unobstructed field.
local open,ready=false,false
nav.drawer=function(available)
  local requested=open
  ready,open=available,false
  return requested and ready
end
tap("close")
assert(ready and not ui.gps and not ui.mapIcon and not ui.panel)
game.info=function() return {menu_open=true} end
open=true
frame()
assert(not ready and not ui.panel)
game.info=function() return {} end
frame()
assert(ready and not ui.panel, "a stale open request must not fire after leaving a menu")
open=true
frame()
assert(ui.panel and ui.accent and ui.map and not ui.gps)
tap("close")
frame()
assert(not ui.panel and not ui.gps)

-- While a connection is blocked, the map still displays the checked leg without
-- drawing an untested line from the player to its first visible point.
local path={{x=0,y=0,z=-50},{x=40,y=0,z=-50},{x=80,y=0,z=-50}}
local waiting={zones={117,116,241},status="Rejoining route",first=1,leg=path}
hud.clear()
require("panel").show(me,screen,2,{tab="map",mode="preview",pin={zone=241},view=waiting},{},false)
assert(ui.route1 and ui.status and not ui.start,"retain route geometry while waiting")
assert(not ui.route1_1, "the remaining route is straight and detached from the player")

-- Move both cards from their actual touch surfaces. A drag starting on End must
-- never count as a tap. Saved anchors survive a reload and a viewport change.
local saves=0
storage.save=function() saves=saves+1 end
local goal={zone=116,x=12,z=10,label="Camp"}
storage.character.destination=goal
local bend={{x=0,y=0,z=0,remaining=22},{x=6,y=0,z=0,remaining=16},
  {x=12,y=0,z=0,remaining=10},{x=12,y=0,z=5,remaining=5},{x=12,y=0,z=10,remaining=0}}
nav.step=function() return true,bend end
me.pos={x=0,y=0,z=0}
local function reload()
  hud.clear()
  -- Reload the modules with the mod sandbox's source API, which has no package table.
  local original_require=require
  local panel=load(TEST.source("panel.lua"),"@panel.lua")()
  local pointer
  require=function(name)
    if name=="panel" then return panel end
    if name=="pointer" then return pointer end
    return original_require(name)
  end
  pointer=load(TEST.source("pointer.lua"),"@pointer.lua")()
  load(TEST.source("init.lua"), "@init.lua")()
  require=original_require
  frame()
end
reload()
local function move_card(id,dx,dy,finish)
  local start=assert(ui[id],id)
  local x,y=start.x+start.w/2,start.y+start.h/2
  assert(touch(41,"start",x,y),"take "..id)
  assert(touch(41,"move",x+dx,y+dy))
  frame()
  assert(touch(41,finish or "end",x+dx,y+dy))
  frame()
end
local turn,bar=assert(ui.turnCard),assert(ui.guiding)
move_card("turnCard",530,122)
assert(math.abs(ui.turnCard.x-turn.x-530)<0.01 and ui.maneuver.x==ui.turnCard.x+124)
assert(ui.guiding.x==bar.x and ui.turnMarka1.x>530)
assert(ui.turnAccent and ui.turnAccent.x==ui.turnCard.x+ui.turnCard.round and ui.turnAccent.y==ui.turnCard.y,
  "the turn accent follows the drag independently of Route and End")
assert(ui.turnAccent.path==ui.accent.path and ui.turnAccent.h==ui.accent.h)
move_card("end",600,-220)
assert(storage.character.destination==goal and not ui.map and saves==2)
assert(math.abs(ui.guiding.x-bar.x-600)<0.01 and ui.stops.x==ui.guiding.x+34 and ui.route.x==ui.guiding.x+398)
local ax,by=ui.turnCard.x,ui.guiding.y
move_card("guiding",-400,-301,"cancel")
assert(ui.guiding.y==by and saves==2)
reload()
assert(ui.turnCard.x==ax and ui.guiding.y==by and storage.character.destination==goal)
move_card("route",4000,4000)
assert(not ui.map and ui.guiding.x+ui.guiding.w<=screen.width and ui.guiding.y+ui.guiding.h<=screen.height)
screen.width,screen.height=800,400
frame()
assert(ui.guiding.x+ui.guiding.w<=800.01 and ui.guiding.y+ui.guiding.h<=400.01)
tap("route")
assert(ui.map and ui.start)
tap("close")
tap("end")
assert(not storage.character.destination and not ui.guiding and not ui.turnCard and not ui.turnAccent)

-- Centre the gesture on a known map point. No placement on release, even if
-- the fingers lift on different frames. Drag the chart, then place a precise pin.
nav.drawer=nil
nav.step=nil
nav.reaches=nil
frame()
handlers.gps()
frame()
local function pinch_at(x,y,from,to)
  assert(touch(71,"start",x-from,y))
  assert(touch(72,"start",x+from,y))
  touch(71,"move",x-to,y)
  frame()
  touch(72,"move",x+to,y)
  frame()
  touch(71,"end",x-to,y)
  frame()
  touch(72,"end",x+to,y)
  frame()
end
local old=ui.map
local cx,cy=old.w/2,old.h/2
pinch_at(cx+30,cy,20,80)
assert(math.abs(ui.map.span-128)<0.01 and not ui.pinDot,"pinch zoom without a drop")
local xworld=old.centre.x+30*old.span/(2*old.w)
assert(math.abs(ui.map.centre.x+30*ui.map.span/(2*old.w)-xworld)<0.001,"zoom around the fingers")
assert(touch(73,"start",cx,cy))
touch(73,"move",cx+13,cy+2)
frame()
touch(73,"end",cx+30,cy)
frame()
assert(not ui.pinDot and math.abs(ui.map.centre.x+60*ui.map.span/(2*old.w)-xworld)<0.001,"pan from the original press")
tap("map",cx+60,cy)
assert(ui.pinDot and ui.map.span==128 and not storage.character.destination)
tap("directions")
for i=1,15 do frame() end
tap("start")
local original=storage.character.destination
assert(math.abs(original.x-xworld)<0.001)
tap("gps")
assert(ui.map.span==128 and ui.startLabel.text=="Resume" and math.abs(ui.pinTail.x-cx-60)<0.01,
  "the resumed Directions page preserves pan and zoom")
tap("compass")
tap("compass")
assert(ui.map.span==512 and ui.route1)
pinch_at(cx,cy,10,80)
assert(ui.map.span==64 and ui.route1)
local function nudge(dx,dy)
  local pin=assert(ui.pinDot)
  local x,y=pin.x+pin.w/2,pin.y+pin.h/2
  assert(touch(74,"start",x,y))
  assert(touch(74,"move",x+dx,y+dy))
  frame()
  assert(touch(74,"end",x+dx,y+dy))
  frame()
end
local walk=require("walk")
local search=walk.search
local plans=0
walk.search=function(...)
  local step=search(...)
  plans=plans+1
  local wait=3
  return function()
    if wait>0 then wait=wait-1 return false end
    return step()
  end
end
nudge(4,3)
assert(plans==1 and ui.activeRoute1 and not ui.route1 and ui.hintLine.text:find("Updating route"),
  "start one new route on release and keep drawing")
walk.search=search
local updated=storage.character.destination
local scale=64/(old.w*2)
assert(math.abs(updated.x-original.x-4*scale)<0.001 and math.abs(updated.z-original.z+3*scale)<0.001,
  "small drag preserves the grab offset from the tip")
for i=1,15 do
  if ui.route1 then break end
  assert(ui.activeRoute1 and ui.map.span==64)
  frame()
end
assert(ui.map.span==64 and ui.route1 and not ui.start and #storage.character.pins==1,"replan on release in the same view")
game.floor=function() return nil end
nudge(10,10)
assert(storage.character.destination==updated and ui.route1,"invalid terrain keeps a checked route")
game.floor=function() return 0 end
pinch_at(cx,cy,80,10)
assert(math.abs(ui.map.span-512)<0.01 and storage.character.destination==updated)
tap("compass")
assert(ui.map.span>512)

-- Zoom in on a leg that extends under the details panel. Hide the remote pin
-- but clip the visible portion of the route to the map.
pinch_at(cx,cy,10,80)
assert(touch(77,"start",cx-70,cy))
touch(77,"move",cx+150,cy)
frame()
touch(77,"end",cx+150,cy)
frame()
assert(not ui.pinDot and not ui.selected and ui.route1,"hide offscreen targets and keep visible segments")
assert(ui.route1.x+ui.route1.x3<=ui.map.w+0.1,"keep the route out of the side panel")
tap("close")
tap("end")
tap("gps")
tap("map",cx,10)
assert(math.abs(ui.pinTail.y-10)<0.01,"the marker tip stays on the point near the top edge")

-- Hiding a preview while the native search is pending must not launch another.
local snapshot
nav.minimap=function(zone,view,pin,pins)
  snapshot={zone=zone,view=view,pin=pin,pins=pins}
end
local count,ready_to_finish=0,false
nav.step=function(start,goals)
  if start then count=count+1 end
  if not ready_to_finish then return false end
  return true,bend
end
tap("directions")
assert(ui.status and not ui.start and count==1)
tap("close")
assert(not ui.panel and not storage.character.destination)
tap("gps")
assert(ui.status and count==1)
ready_to_finish=true
frame()
assert(ui.start and count==1 and not storage.character.destination)
tap("start")
assert(ui.turnCard and ui.maneuver.text=="Turn left" and count==1)
assert(snapshot and snapshot.pin==storage.character.destination and snapshot.view.path,"share the active path")
tap("end")
frame()
assert(not snapshot.pin and not snapshot.view and snapshot.pins==storage.character.pins,"clear guidance, keep saved pins")
ready_to_finish=false
handlers.gps("zone","241")
frame()
assert(ui.turnCard and ui.turnStatus and not ui.maneuver)
tap("gps")
assert(ui.brand.text=="Directions" and ui.stop and not ui.start and count==2,
  "the player can end an active search from the reopened Directions page")
tap("stop")
assert(ui.brand and ui.brand.text=="Navigator" and ui.find and not ui.route1 and not storage.character.destination and count==2)
assert(not snapshot.pin and not snapshot.view and snapshot.pins==storage.character.pins,
  "the Mini Map should drop the old route while Navigator is still open")

-- Journal actions carry a stable log key and preview without replacing the active destination.
tap("close")
handlers.gps("zone","241")
local previous=storage.character.destination
local focus,requested=nil,true
nav.drawer=function(available)
  if available and requested then requested=false return true,"m:2:0" end
end
nav.picker=function(ids,near,label,key) focus=key return true end
local target={zone=me.zone,x=15,y=0,z=0,label="Hakkuru-Rinkuru"}
nav.choice=function() return -2,"",target end
ready_to_finish=true
frame()
assert(focus=="m:2:0","open the selected journal entry")
assert(ui.brand.text=="Directions" and ui.label.text==target.label and ui.start,
  ui.brand.text.." / "..ui.label.text.." / "..(ui.status and ui.status.text or "ready"))
assert(storage.character.destination==previous,"preview must not replace an active route")
nav.drawer=nil
tap("close")
tap("gps")
assert(ui.stop and storage.character.destination==previous,"resume the old route on cancel")

-- Missing entities and cancelled searches leave the live route alone.
local warning
chat.add=function(s) warning=s end
nav.choice=function() return -2,"",nil end
tap("zones")
assert(warning and warning:find("no longer available") and storage.character.destination==previous)
nav.choice=function() return -1,"" end
tap("zones")
assert(ui.stop and storage.character.destination==previous)
-- Reaching a quest target offers the other steps, without advancing automatically.
target.entry="m:2:0"
nav.choice=function() return -2,"",target end
tap("zones")
tap("start")
me.pos={x=target.x,y=target.y,z=target.z}
frame()
assert(ui.arrived and ui.otherSteps and storage.character.destination==target,"choose a step at arrival")
nav.choice=function() return -1,"" end
tap("otherSteps")
assert(focus==target.entry and storage.character.destination==target)

-- Opening a drawer tool must not claim the controller before a usable view exists.
do
  storage.character={pins={{zone=100,x=0,z=0,label="Camp"}}}
  local request,modal,early=false,false,false
  nav={
    drawer=function(available)
      local open=request
      request=false
      return available and open
    end,
    visible=function(on)
      if on and (not ui.close or not ui.shade) then early=true end
      modal=on
    end,
    picker=function() error("drawer Open must not load search") end
  }
  me.zone,map.zone=100,100
  me.pos={x=0,y=0,z=0}
  game.info=function() return {} end
  game.map=function() return map end
  reload()
  request=true
  frame()
  assert(not early,"drawer hid the controls before drawing the map and its Close control")
  assert(modal and ui.close and ui.find and ui.pins,"a normal drawer open must be ready in one frame")
  tap("close")
  assert(not modal and not ui.shade)
  local oldWidth=screen.width
  screen.width=0
  request=true
  frame()
  assert(not modal,"never hide the controls during a zero-size surface transition")
  screen.width=oldWidth
  frame()
  assert(modal and ui.close)
  tap("close")
  local original=game.map
  game.map=function() error("map is unavailable") end
  request=true
  frame()
  assert(not modal and not ui.shade and warning and warning:find("open"),"a failed open must give control back")
  game.map=original
  request=true
  frame()
  assert(modal and ui.find,"open again after failure")
  local bounds=hud.bounds
  hud.bounds=function(id) if id~="map" then return bounds(id) end end
  frame()
  assert(modal and ui.close and ui.loadingMap,"the panel should stay usable while the texture loads")
  hud.bounds=bounds
  frame()
  assert(not ui.loadingMap and modal)
  hud.bounds=function() return nil end
  for i=1,10 do frame() end
  assert(not modal and not ui.shade,"release a panel that never received a Close hit target")
  hud.bounds=bounds
  request=true
  frame()
  assert(modal and ui.close and ui.find)
  tap("close")
end

-- Saves are intentional bookmarks, independent of route replacement or cancellation.
do
  storage.character={}
  local reply
  nav={picker=function(_,_,label,_,saving)
    assert(saving and label)
    return true
  end,choice=function()
    if reply then local r=reply reply=nil return r[1],r[2] end
  end}
  reload()
  tap("gps")
  assert(ui.saveHere and ui.pins and not ui.savePin,"offer Save here on an empty map")
  assert(ui.findLabel.text=="Search" and not ui.directionsIcona1,"simple Search with no overlapping arrow")
  assert(ui.pins.round>0 and ui.saveHere.round>0 and ui.pins.x>=ui.saveHere.x+ui.saveHere.w+6)
  tap("saveHere")
  reply={-1,""}
  frame()
  assert(not storage.character.pins and ui.find)
  tap("saveHere")
  local capture=me.pos.x
  me.pos.x=me.pos.x+2
  reply={0,"Camp"}
  frame()
  assert(storage.character.pins[1].x==capture and not storage.character.destination)
  assert(ui.saveNotice and ui.pins)
  tap("map",ui.map.x+ui.map.w/2+30,ui.map.y+ui.map.h/2)
  assert(ui.savePin and ui.zonesLabel.text=="Search")
  assert(ui.cancelLabel.text=="Clear" and ui.cancel.y+ui.cancel.h+6<ui.saveHere.y)
  assert(ui.savePin.x>=ui.saveHere.x+ui.saveHere.w+6 and ui.pins.y+ui.pins.h<ui.saveHere.y)
  tap("savePin")
  reply={0,"Camp"}
  frame()
  local pins=storage.character.pins
  assert(#pins==2 and pins[1].label~=pins[2].label and not storage.character.destination)
  assert(ui.directions,"save leaves the dropped pin selected")
  tap("pins")
  assert(ui.row1 and ui.row2)
  tap("row1")
  tap("directions")
  for i=1,12 do frame() end
  tap("start")
  local original=storage.character.destination
  assert(original and #pins==2)
  tap("gps")
  tap("back")
  tap("saveHere")
  reply={0,"My spot"}
  frame()
  assert(storage.character.destination==original and #pins==3)
  tap("pins")
  tap("row3")
  tap("directions")
  for i=1,12 do frame() end
  tap("start")
  assert(#pins==3 and storage.character.destination~=original,"switching destinations must keep bookmarks")
  reload()
  tap("gps")
  tap("back")
  tap("pins")
  assert(ui.row3 and not ui.row4)
end

-- A chart is for the voyage, not a world projection of the deck. Crew and
-- passengers remain selectable even when the chart hasn't loaded.
do
  local voyage={zone=245,label="Lower Jeuno",travel="ship",landing=246}
  storage.character={destination=voyage}
  me.zone,me.pos=225,{x=0,y=0,z=0}
  local chart={zone=225,number=0,kind="no_map_needed",owned=false,origin={x=-100,y=-120},px_per_unit=2}
  local sailor={id=5,name="Crew",kind="npc",pos={x=8,y=0,z=2},targetable=true,distance=8}
  local passenger={id=6,name="Passenger",kind="player",pos={x=12,y=0,z=0},targetable=true,distance=12}
  game.map=function() return chart end
  game.entities=function() return {passenger,sailor,{me=true,name="Self",kind="player"},
    {name="Hidden",hidden=true,kind="npc",targetable=true,pos=sailor.pos}} end
  game.entity=function(id) return id==5 and sailor or id==6 and passenger or nil end
  nav=nil
  reload()
  tap("gps")
  assert(ui.chart and ui.chart.me==false and ui.chart.span==512 and not ui.map and ui.close)
  assert(ui.near1Label.text=="Crew" and ui.near2Label.text=="Passenger" and not ui.near3)
  tap("near1")
  for i=1,8 do frame() end
  assert(ui.goal.text=="Crew" and storage.character.destination==voyage)
  tap("end")
  chart=nil
  tap("gps")
  assert(ui.near2 and ui.close and not ui.chart,"no map must not block onboard guidance")
  tap("near2")
  for i=1,8 do frame() end
  assert(ui.goal.text=="Passenger" and storage.character.destination==voyage)
  passenger=nil
  for i=1,10 do frame() end
  assert(ui.goal.text=="Lower Jeuno" and storage.character.destination==voyage)
  me.zone=246
  handlers.zone_change()
  frame()
  assert(storage.character.destination==voyage and voyage.onFoot)
end

-- The deck may finish loading while the passenger is standing still.
do
  local area,mini
  storage.character={destination={zone=241,label="Windurst Woods",travel="ship",landing=240}}
  game.key_items=function() return {8} end
  game.zone_lines=function() return {} end
  game.floor=function(x,z,y) return y end
  game.map=function() return nil end
  me.zone,me.pos=246,{x=-6,y=10.45,z=-117}
  draw.to_screen=function() return nil end
  nav={sub_area=function() return area end,
       minimap=function(_,active) mini=active end,
       reaches=function() return true end,
       step=function()
         local path={}
         for i=0,11 do path[i+1]={x=-6+i*2,y=10.45+i*1.55/11,z=-117,remaining=22-i*2} end
         return true,path
       end}
  reload()
  frame()
  assert(mini and mini.path and ui.maneuver,mini and mini.status or "expected an approach path")
  area=476
  frame()
  assert(ui.turnStatus and ui.turnStatus.text=="Ride Airship" and not ui.maneuver)
  assert(mini.at_stop and not mini.path and not mini.trail and not next(shapes))
  me.zone=225
  handlers.zone_change()
  frame()
  assert(ui.turnStatus.text=="In transit")
end

-- Only Start commits the chosen mode. It survives reloading the UI.
do
  me.zone,me.pos=100,{x=0,y=0,z=0}
  map.zone,map.owned,map.kind=100,true,"map"
  game.map=function() return map end
  storage.character={destination={zone=100,x=10,y=0,z=0,label="Test pin",travel="walk"}}
  nav={travel_speeds=function() return 5,10 end}
  reload()
  tap("gps")
  tap("travelChocobo")
  assert(ui.estimate.text:find("~1s") and storage.character.destination.travel=="walk")
  tap("close")
  assert(ui.stops.text:find("~2s") and storage.character.destination.travel=="walk")
  tap("gps")
  tap("travelChocobo")
  tap("start")
  assert(storage.character.destination.travel=="chocobo" and ui.stops.text:find("~1s"))
  reload()
  tap("gps")
  assert(ui.startLabel.text=="Resume" and ui.estimate.text:find("~1s"))
end
