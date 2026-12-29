local links = require("links")
local estimate=require("estimate")
local M = {}
local ink,blue,pale={13,21,40,255},{27,46,72,255},{233,242,255,255}
local gold,teal,muted={255,204,112,255},{143,243,255,255},{159,186,201,255}
local zones

function M.name(id)
  return res.zone(id) or ("Zone "..id)
end

function M.zones()
  if zones then return zones end
  local ids = {}
  for id, list in pairs(links) do
    ids[id] = true
    for i=2,#list,2 do ids[list[i]]=true end
  end
  zones = {}
  for id in pairs(ids) do zones[#zones+1] = {zone=id, label=M.name(id)} end
  table.sort(zones, function(a,b) return a.label < b.label end)
  return zones
end

-- Android offers fingers to touch filters before converting them to game pointer events.
-- Use the actual drawn rectangles. Mouse clicks still go through hud.on.
local targets, held, pending = {}
local moving,draw_controls,location
local card_positions={}

function M.update_location(me)
  if location then location(me) end
end
local pinch,transform

function M.reset(keep_map)
  targets,pending,transform={},nil,nil
  if not keep_map then held,pinch=nil,nil end
  moving,draw_controls,location=nil,nil,nil
  card_positions={}
end

local function inside(id, e)
  local r = hud.bounds(id)
  return r and e.x >= r.x and e.x < r.x+r.w and e.y >= r.y and e.y < r.y+r.h
end

local function spread(a,b)
  return math.max(1,math.sqrt((a.x-b.x)^2+(a.y-b.y)^2))
end

function M.touch(e)
  -- Once either finger has zoomed, neither release may select or place a pin.
  if pinch then
    local finger=pinch[e.id]
    if not finger then return e.kind=="start" and inside("map",e) end
    if not pinch.ended and e.kind~="cancel" and e.x and e.y then
      finger.x,finger.y=e.x,e.y
      local a,b=pinch.a,pinch.b
      pinch.apply(pinch.x,pinch.y,(a.x+b.x)/2,(a.y+b.y)/2,spread(a,b)/pinch.distance)
    end
    if e.kind=="end" or e.kind=="cancel" then
      pinch[e.id]=nil
      if pinch.ended then pinch=nil else pinch.ended=true end
    end
    return true
  end
  if e.kind == "start" then
    if e.blocked or #targets == 0 then return false end
    if transform and held and (held.item.id=="map" or held.item.id=="selected") and inside("map",e) then
      local a,b={x=held.px or held.x,y=held.py or held.y},{x=e.x,y=e.y}
      if held.item.id=="selected" then held.item.drag({kind="cancel"}) end
      pinch={a=a,b=b,[held.id]=a,[e.id]=b,x=(a.x+b.x)/2,y=(a.y+b.y)/2,distance=spread(a,b),apply=transform}
      held=nil
      return true
    end
    for i=#targets,1,-1 do
      local item = targets[i]
      if inside(item.id,e) then
        if held then return true end
        held = {id=e.id, item=item,x=e.x,y=e.y}
        return true
      end
    end
  elseif held and held.id == e.id then
    local drag=held.item.drag
    held.px,held.py=e.x,e.y
    local threshold=held.item.id=="selected" and 3 or 8
    if drag and e.x and e.y and (held.moved or (e.x-held.x)^2+(e.y-held.y)^2>=threshold^2) then
      held.moved=true
      e.dx,e.dy=e.x-held.x,e.y-held.y
      if e.kind=="end" then pending=function() drag(e) end else drag(e) end
    elseif e.kind=="cancel" and drag then
      drag(e)
    elseif e.kind == "end" and inside(held.item.id,e) then
      local item = held.item
      pending = function() item.action(e) end
    end
    if e.kind ~= "move" then held = nil end
    return true
  end
  return false
end

function M.touching()
  return held~=nil or pinch~=nil
end

function M.run_tap()
  local action = pending
  pending = nil
  if action then action() end
end

local drag_dx, drag_dy = 0, 0
local function click(id, action, drag, wheel)
  targets[#targets+1] = {id=id, action=action, drag=drag}
  hud.on(id, function(_, e)
    if e.kind == "click" and e.button == "left" then action(e)
    elseif drag and e.kind=="drag" then
      local ddx,ddy=(e.dx or 0)-drag_dx,(e.dy or 0)-drag_dy
      drag_dx,drag_dy=e.dx or 0,e.dy or 0
      if ddx~=0 or ddy~=0 then drag({kind="move",x=e.x,y=e.y,dx=ddx,dy=ddy}) end
    elseif drag and e.kind=="drag_end" then
      drag_dx,drag_dy=0,0
      drag({kind="end",x=e.x,y=e.y,dx=0,dy=0})
    elseif wheel and e.kind=="wheel" then wheel(e) end
  end)
end


function M.ids()
  local ids,nearby={},{}
  for _,p in ipairs(M.zones()) do ids[#ids+1]=p.zone end
  local me=game.player()
  local row=links[me.zone] or {}
  local live={}
  for _,line in ipairs(game.zone_lines()) do live[line.name:sub(1,4)]=true end
  for i=1,#row,2 do
    if live[row[i]] then nearby[#nearby+1]=row[i+1] end
  end
  return ids,nearby
end

local function short(s,max)
  local cut=utf8.offset(s,max+1)
  return cut and s:sub(1,cut-1).."..." or s
end

-- Use the same physical pixel scale for HUD geometry and both text renderers.
local function kit(screen,u)
  local function box(id,x,y,w,h,c,layer,r,edge)
    local paint=(r and r>0 and hud.bubble) or hud.rect
    paint(id,{x=x*u,y=y*u,w=w*u,h=h*u,colour=c,layer=layer or 8,round=(r or 0)*u,edge=edge,edge_w=1.25*u})
  end
  local function text(id,x,y,value,size,c,bold,align)
    hud.text(id,{x=x*u,y=y*u,text=value,align=align or "left",size=size*u/(screen.text_em or 14*(screen.ui_scale or 1)),
      colour=c or pale,font=bold and "bold" or "regular",layer=15})
  end
  local function tri(id,x,y,a,b,c,d,e,f,col,layer)
    hud.tri(id,{x=x*u,y=y*u,x1=a*u,y1=b*u,x2=c*u,y2=d*u,x3=e*u,y3=f*u,colour=col,layer=layer or 13})
  end
  local function line(id,x,y,dx,dy,width,col,layer)
    local len=math.sqrt(dx*dx+dy*dy)
    if len<0.01 then return end
    local ox,oy=-dy*width/len/2,dx*width/len/2
    tri(id.."1",x,y,-ox,-oy,ox,oy,dx-ox,dy-oy,col,layer)
    tri(id.."2",x,y,ox,oy,dx+ox,dy+oy,dx-ox,dy-oy,col,layer)
  end
  local function button(id,x,y,w,h,label,fn,fill,fg,border)
    box(id,x,y,w,h,fill or blue,10,11,border)
    text(id.."Label",x+w/2,y+(h-22)/2,label,18,fg or pale,true,"center")
    if fn then click(id,fn) end
  end
  return box,text,tri,line,button
end

local clear,edge,dark,red={0,0,0,1},{47,93,143,255},{8,28,47,255},{245,91,79,255}
-- Keep the neon trim inset between the rounded corners on both draggable cards.
local function card(box,u,id,trim,x,y,w,h,layer,radius,border)
  local old=card_positions[id]
  if old and old.x==x and old.y==y and old.u==u then return end
  box(id,x,y,w,h,ink,layer,radius,border)
  local strip={x=(x+radius)*u,y=y*u,w=(w-2*radius)*u,h=2*u,layer=layer+1}
  -- Passing a path to hud.image decodes the PNG. A drag only changes the bounds.
  if old then hud.set(trim,strip)
  else strip.path="accent.png" hud.image(trim,strip) end
  card_positions[id]={x=x,y=y,u=u}
end

function M.clear_turn()
  card_positions.turnCard=nil
  hud.remove("turnCard")
  hud.remove("turnAccent")
end

local function instructions(view,pin,detail)
  local list={}
  local function add(title,sub) list[#list+1]={title=title,sub=sub} end
  local zones,d=view.zones,view.distance
  local rides=zones.rides or {}
  local function onward(i)
    local ride=rides[i-1]
    if ride then
      add(ride.label.." to "..M.name(zones[i]),ride.label=="Home Point" and "Choose a registered crystal" or "Check departure and fare")
    else
      add(detail and "Continue to "..M.name(zones[i]) or M.name(zones[i]),i==#zones and "Destination" or "Next zone")
    end
  end
  if detail then
    for _,turn in ipairs(view.turns) do
      if turn.index>=view.first and (not view.entry or turn.remaining<=view.entry.remaining) then
        add(turn.label,math.max(0,math.ceil(d-turn.remaining))..(#list==0 and " yalms ahead" or " yalms later"))
        d=turn.remaining
      end
    end
    if zones.stop then
      add("Walk to "..zones.stop.label,math.ceil(d).." yalms")
      if zones[2] then onward(2) end
    else add(zones[2] and "Enter "..M.name(zones[2]) or "Arrive at pin",math.ceil(d).." yalms") end
    for i=3,#zones do onward(i) end
  else
    add(M.name(zones[1]),math.ceil(d).." yalms"..(zones.stop and " to "..zones.stop.label or zones[2] and " to "..M.name(zones[2]) or " to pin"))
    if not zones[2] then add(pin.label or "Map pin","Destination") end
    for i=2,#zones do onward(i) end
  end
  return list
end

local function turn_icon(line,id,x,y,left,col)
  local d=left and -1 or 1
  line(id.."a",x-6*d,y+8,0,-11,2.2,col)
  line(id.."b",x-6*d,y-3,14*d,0,2.2,col)
  line(id.."c",x+8*d,y-3,-5*d,-5,2.2,col)
  line(id.."d",x+8*d,y-3,-5*d,5,2.2,col)
end

-- Store fractions of the space the card can move through, not pixel offsets.
local function position(screen,u,id,w,h)
  local xmax,ymax=math.max(0,screen.width/u-w),math.max(0,screen.height/u-h)
  local account=storage and storage.account
  local place=moving and moving.id==id and moving.place or account and account[id]
  if place then return place.x*xmax,place.y*ymax end
  -- Only defaults avoid the stock L1/L2 stack. A saved placement always wins.
  if id=="turnCard" then return math.min(xmax,screen.width/u*0.1125+60),math.min(20,ymax) end
  return math.min(20,xmax),math.max(0,ymax-19)
end

local function card_drag(screen,u,id,w,h)
  return function(e)
    if e.kind=="cancel" then moving=nil return end
    if not moving then
      local x,y=position(screen,u,id,w,h)
      moving={id=id,x=x,y=y}
    end
    local function axis(pixel,space)
      return math.min(1,math.max(0,pixel/math.max(1,space)))
    end
    moving.place={x=axis(moving.x+e.dx/u,screen.width/u-w),y=axis(moving.y+e.dy/u,screen.height/u-h)}
    if e.kind=="end" then
      storage.account[id]=moving.place
      moving=nil
      storage.save()
    end
  end
end

-- Keep the current zone in the distance header and the next stops on a single line.
-- The full itinerary stays in Directions. This label never captures a touch.
local function itinerary(hops,name,limit)
  if not hops or not hops[2] then return end
  local last=math.min(4,#hops)
  local names={}
  for i=2,last do names[#names+1]=name(hops[i]) end
  local function line()
    local suffix=last<#hops and " > +"..(#hops-last) or ""
    return table.concat(names," > ")..suffix
  end
  if last==4 and (utf8.len(line()) or #line())>limit then
    table.remove(names)
    last=3
  end
  if (utf8.len(line()) or #line())>limit then
    local chars=math.max(6,math.floor((limit-(last<#hops and 6 or 0)-3)/#names)-3)
    for i,value in ipairs(names) do names[i]=short(value,chars) end
  end
  return line()
end

function M.guidance(screen,u,view,mode,x,y,label,line,name)
  local box,text,_,stroke=kit(screen,u)
  local full=screen.width/u
  local maxw=math.max(220,math.min(390,full*0.77-580,full*0.46-210))
  local stops=itinerary(view.zones,name,math.floor((maxw-14)/6.2))
  local n=stops and (utf8.len(stops) or #stops) or 0
  local width=math.min(maxw,math.max(34+9*(utf8.len(line) or #line),18+7.7*n))
  local cx=math.min(full-width/2-4,math.max(width/2+4,x/u))
  box("distanceCard",cx-width/2,y/u,width,stops and 55 or 36,{7,20,38,236},9,9)
  local function fit(value,preferred)
    local chars=math.max(1,utf8.len(value) or #value)
    return math.max(11,math.min(preferred,(width-16)/(chars*0.52)))
  end
  text("distance",cx,y/u+6,short(line,38),fit(line,18),pale,false,"center")
  if stops then text("zoneStrip",cx,y/u+31,stops,fit(stops,15),teal,false,"center")
  else hud.remove("zoneStrip") end
  -- Keep the drag target alive between manoeuvres, including on a straight final leg.
  local tx,ty=position(screen,u,"turnCard",224,84)
  card(box,u,"turnCard","turnAccent",tx,ty,224,84,10,16,{54,226,255,255})
  local turn=view.next_turn
  if view.distance then
    hud.remove("turnStatus")
    local ahead=math.max(0,math.ceil(view.distance-(turn and turn.remaining or 0)))
    local suffix=turn and " ahead" or view.zones and view.zones.stop and " to stop" or view.zones and view.zones[2] and " to exit" or " to pin"
    local icon_x,icon_y=tx+34,ty+42
    if turn and turn.label~="Turn around" then
      turn_icon(stroke,"turnMark",icon_x,icon_y,turn.label=="Turn left",pale)
    else
      local direction=turn and -1 or 1
      stroke("turnMarka",icon_x,icon_y+10*direction,0,-20*direction,2.2,pale)
      stroke("turnMarkb",icon_x,icon_y-10*direction,7,7*direction,2.2,pale)
      stroke("turnMarkc",icon_x,icon_y-10*direction,-7,7*direction,2.2,pale)
      hud.remove("turnMarkd1")
      hud.remove("turnMarkd2")
    end
    if turn then
      hud.remove("continueTo")
      text("maneuver",tx+62,ty+14,turn.label,22,pale,true)
    else
      text("maneuver",tx+54,ty+6,"Continue to",16,teal,true)
      local size=math.max(12,math.min(18,292/math.max(1,utf8.len(label) or #label)))
      text("continueTo",tx+54,ty+28,short(label,22),size,pale,true)
    end
    text("ahead",tx+(turn and 62 or 54),ty+(turn and 47 or 54),ahead..(ahead==1 and " yalm" or " yalms")..suffix,16,{180,226,223,255})
  else
    hud.remove("maneuver")
    hud.remove("continueTo")
    for _,part in ipairs({"a","b","c","d"}) do
      hud.remove("turnMark"..part.."1")
      hud.remove("turnMark"..part.."2")
    end
    text("turnStatus",tx+16,ty+15,view.status or "Finding path",18,pale,true)
    text("ahead",tx+16,ty+46,short(label,21),16,{180,226,223,255})
  end
  local title=mode=="arrow" and "Arrow" or mode=="trail" and "Trail" or "Both"
  local remaining=view.distance and (math.ceil(view.distance).." y this zone") or view.status or label
  local left,top=position(screen,u,"guiding",375,72)
  if draw_controls then draw_controls(left,top) end
  local line=view.estimate and estimate.label(view.estimate,true) or title.." · "..short(remaining,17)
  text("stops",left+17,top+38,line,math.min(16,310/(utf8.len(line) or #line)),muted)
end

-- Clip a segment to the map before emitting triangles. A long straight line can
-- cross the entire viewport with both endpoints outside it when zoomed in.
local function clip(x,y,dx,dy,w,h)
  local lo,hi=0,1
  local function axis(p,d,limit)
    if d==0 then return p>=0 and p<=limit end
    local a,b=-p/d,(limit-p)/d
    lo,hi=math.max(lo,math.min(a,b)),math.min(hi,math.max(a,b))
    return lo<hi
  end
  if axis(x,dx,w) and axis(y,dy,h) then
    return x+dx*lo,y+dy*lo,dx*(hi-lo),dy*(hi-lo)
  end
end

function M.show(me,screen,u,state,app,arrive,map)
  M.reset(state and state.tab=="map" and (pinch or held and held.item.id=="map" and held.moved))
  local box,text,tri,line,button=kit(screen,u)
  local W,H=screen.width/u,screen.height/u
  local active=app.active and app.active() or storage.character.destination
  if not state then
    if not (nav and nav.drawer) then
      local x,y=W-85,22
      box("gps",x,y,60,60,{13,34,57,246},9,20,teal)
      hud.image("mapIcon",{path="map.png",x=(x+12)*u,y=(y+12)*u,w=36*u,h=36*u,layer=13})
      click("gps",function() app.reopen() end)
    end
    if arrive then
      local x,y=W/2-176,H/2-113
      local entry=active.entry
      box("arrival",x,y,352,entry and 178 or 121,ink,8,18,edge)
      click("arrival",function() end)
      text("arrived",W/2,y+16,entry and "At your objective" or "Arrived. Remove this pin?",22,pale,true,"center")
      if entry then
        button("otherSteps",x+16,y+114,320,46,"Choose another step",function()
          app.open("map")
          app.picker(nil,entry)
        end,blue,teal,edge)
      end
      button("keep",x+16,y+58,154,46,"Keep",app.keep)
      button("delete",x+182,y+58,154,46,"Remove",function() app.remove(false) end,teal,dark)
    elseif active then
      local function idle() end
      local drag=card_drag(screen,u,"guiding",375,72)
      click("turnCard",idle,card_drag(screen,u,"turnCard",224,84))
      click("guiding",idle,drag)
      click("route",function() app.reopen(true) end,drag)
      click("end",function() app.go(nil) end,drag)
      local last_x,last_y
      draw_controls=function(x,y)
        if x==last_x and y==last_y then return end
        last_x,last_y=x,y
        card(box,u,"guiding","accent",x,y,375,72,8,15,edge)
        text("goal",x+17,y+12,short(active.label or M.name(active.zone),17),19,pale,true)
        button("route",x+199,y+13,78,45,"Route",nil,blue,pale,edge)
        button("end",x+296,y+13,61,45,"End",nil,blue,{255,144,156,255},edge)
      end
      draw_controls(position(screen,u,"guiding",375,72))
    end
    return
  end

  local preview,detail=state.mode=="preview",state.steps
  local view=state.previous_line or state.view
  local pin=state.pin or active
  local a=W-378
  local left=a+20
  local function back() app.open("map") end
  box("shade",0,0,W,H,{11,32,40,255},4)
  click("shade",function() end)
  hud.image("panel",{path="panel.png",x=a*u,y=0,w=378*u,h=H*u,layer=8})
  hud.image("accent",{path="accent.png",x=(a+16)*u,y=0,w=346*u,h=2.5*u,layer=11})
  click("panel",function() end)
  box("divider",a,0,1,H,{54,226,255,140},9)
  local function rule(id,y) box(id,left,y,338,1,{43,61,84,255},9) end
  local function link(id,x,y,w,label,fn,colour,align)
    box(id,x,y,w,44,clear,10)
    text(id.."Label",x+(align=="right" and w or 0),y+11,label,18,colour or teal,false,align)
    click(id,fn)
  end
  local function close(id,x,action,is_back)
    box(id,x,18,43,43,{31,45,67,255},10,22)
    if is_back then
      line("west",x+12,39,18,0,2,pale)
      line("up",x+12,39,8,-8,2,pale)
      line("down",x+12,39,8,8,2,pale)
    else
      line("crossA",x+15,33,13,13,2,pale)
      line("crossB",x+15,46,13,-13,2,pale)
    end
    click(id,action)
  end
  close("close",W-62,app.close)
  if preview then
    close("back",left,function()
      if detail then app.options(state.guidance,false) else app.back() end
    end,true)
    text("brand",a+189,24,detail and "Steps" or "Directions",25,pale,true,"center")
  else
    text("brand",left,24,"Navigator",25,teal,true)
  end

  if state.tab~="map" then
    local saved=state.tab=="pins"
    local list=saved and (storage.character.pins or {}) or M.zones()
    local page=state.page or 1
    text("kind",30,30,saved and "Saved locations" or "Walking destinations",25,pale,true)
    button("mapTab",left,89,338,50,"Back to map",back,teal,dark)
    for i=1,6 do
      local n=(page-1)*6+i
      local item=list[n]
      if not item then break end
      local y=80+(i-1)*62
      button("row"..i,24,y,a-(saved and 150 or 48),50,short(item.label or M.name(item.zone),30),
        function() app.open("map",item,"draft") end)
      if saved then
        button("del"..i,a-116,y,92,50,state.mode==n and "Confirm" or "Delete",function()
          if state.mode==n then app.delete_saved(n) else app.open("pins",nil,n,page) end
        end)
      end
    end
    if #list==0 then text("empty",30,105,"No saved locations",20,muted) end
    local function page_to(i) app.open(state.tab,nil,nil,i) end
    if page>1 then button("prev",24,470,96,46,"Back",function() page_to(page-1) end) end
    if page*6<#list then button("next",a-120,470,96,46,"Next",function() page_to(page+1) end) end
    return
  end

  if map==nil then map=game.map() end
  local valid=map and map.owned and map.kind=="map" and map.zone==me.zone and map.px_per_unit>0
  local function dot(id,x,y,r,c,outline,layer)
    box(id,x-r,y-r,r*2,r*2,c,layer or 10,r,outline)
  end
  if valid then
    -- One transform for the map, route, current position and inverse touch coordinates.
    -- Fill the left pane, fitting the entire leg vertically when necessary.
    local k,o=map.px_per_unit,map.origin
    local function pixel(p) return p.x*k-o.x,-p.z*k-o.y end
    local _,my=pixel(me.pos)
    local local_pin=pin and pin.x and pin.zone==me.zone and (not pin.map or pin.map==map.number)
    local lo,hi=my,my
    local function include(q)
      local _,py=pixel(q)
      lo,hi=math.min(lo,py),math.max(hi,py)
    end
    if local_pin then include(pin) end
    local route=view and (view.path or view.leg)
    if route then for i=view.first,#route do include(route[i]) end end
    local scale=math.min(a/512,(H-138)/math.max(1,hi-lo))
    if state.overview then scale=math.min(H,a)/512 end
    local mid=256
    local half=H/(2*scale)
    if half<256 then mid=math.max(half,math.min(512-half,(lo+hi)/2)) end
    local centre=256
    local camera=state.camera
    if camera and camera.zone==map.zone and camera.page==map.number then
      centre,mid,scale=camera.x,camera.y,a/camera.span
    end
    local ox,oy=a/2-centre*scale,H/2-mid*scale
    -- Keep the map pixel under the gesture centre fixed, including when the
    -- fingers translate and spread together. Vana clamps the texture span to 16..2048.
    transform=function(x,y,nx,ny,zoom)
      local span=math.max(16,math.min(2048,512*a/math.min(H,a),a/(scale*zoom)))
      local function axis(p,q,origin,size)
        local pixel=(p/u-origin)/scale-(q/u-size/2)*span/a
        local margin=math.min(256,math.max(0,size/2-52)*span/a)
        return math.max(margin,math.min(512-margin,pixel))
      end
      app.viewport({x=axis(x,nx,ox,a),y=axis(y,ny,oy,H),span=span,page=map.number,zone=map.zone})
    end
    local adjust=transform
    local function project(q)
      local px,py=pixel(q)
      if px<0 or py<0 or px>=512 or py>=512 then return end
      return ox+px*scale,oy+py*scale
    end
    local function visible(x,y)
      return x and x>=0 and x<a and y>=0 and y<H
    end
    local function drop(e)
      local now=game.map()
      if not now or not now.owned or now.zone~=map.zone or now.number~=map.number then return end
      local px,py=(e.x/u-ox)/scale,(e.y/u-oy)/scale
      if px<0 or px>=512 or py<0 or py>=512 then return end
      local wx,wz=(px+o.x)/k,-(py+o.y)/k
      local h=game.floor(wx,wz,game.player().pos.y)
      if not h then chat.add("Navigator: Pick a point on the ground.") return end
      -- Preserve the exact chart transform even on the first placement, before any zoom.
      app.viewport({x=centre,y=mid,span=a/scale,page=map.number,zone=map.zone})
      local relocate=local_pin and pin==active and state.mode~="draft" and state.mode~="remove"
      local title=(relocate or state.mode=="move" or e.dragged) and pin and pin.label or "Map pin"
      local next_pin={zone=map.zone,x=wx,y=h,z=wz,map=map.number,label=title}
      if relocate then app.relocate(next_pin)
      elseif preview then app.preview(next_pin,state.guidance)
      else app.open("map",next_pin,"draft") end
    end
    hud.map("map",{x=0,y=0,w=a*u,h=H*u,centre={x=(o.x+centre)/k,z=-(o.y+mid)/k},span=a/scale,me=false,alpha=1,layer=5})
    click("map",drop,function(e)
      if e.kind~="cancel" then adjust(0,0,e.dx,e.dy,1) end
    end,function(e)
      local factor=(e.dy or 0)>0 and 1.15 or (1/1.15)
      adjust(e.x,e.y,e.x,e.y,factor)
    end)
    box("tint",0,0,a,H,{5,28,38,68},6)
    local tx,ty
    if route then
      -- A proposed pin has no directions yet. Keep the current route subdued behind it.
      local draft=state.previous_line or state.mode=="draft" or state.mode=="move"
      local colour=draft and {98,163,185,210} or {70,210,244,255}
      local id=draft and "activeRoute" or "route"
      local ax,ay=project(view.path and me.pos or route[view.first])
      local n=0
      for i=view.first,#route do
        local bx,by=project(i==view.first and view.entry or route[i])
        if bx and ax then
          local dx,dy=bx-ax,by-ay
          local cx,cy
          if i<#route then cx,cy=project(route[i+1]) end
          local straight=cx and (cx-bx)*dx+(cy-by)*dy>0
            and ((cx-bx)*dy-(cy-by)*dx)^2<0.01*(dx*dx+dy*dy)
          if not straight and (dx*dx+dy*dy>4 or i==#route) then
            local x,y,w,h=clip(ax,ay,dx,dy,a-6.5,H)
            if x then
              local tail=n==0 and "" or tostring(n).."_"
              line("border"..tail,x,y,w,h,13,dark,7)
              line(id..tail,x,y,w,h,7,colour,8)
              if n>0 and visible(ax,ay) then
                dot("rim"..n,ax,ay,6.5,dark,nil,7)
                dot("join"..n,ax,ay,3.5,colour,nil,8)
              end
              n=n+1
            end
            ax,ay=bx,by
          end
        else ax,ay=bx,by end
      end
      if preview then tx,ty=ax,ay end
    end
    if local_pin then tx,ty=project(pin) end
    -- Update only the marker while turning in place. Rebuilding the panel cancels map gestures.
    local last_x,last_y,last_heading,loading
    location=function(player)
      -- Map textures are decoded asynchronously. Keep the controls usable in the meantime.
      local waiting=not hud.bounds("map")
      if waiting~=loading then
        if waiting then text("loadingMap",a/2,H/2-60,"Loading map…",19,pale,true,"center")
        elseif loading then hud.remove("loadingMap") end
        loading=waiting
      end
      local px,py=project(player.pos)
      local angle=player.heading
      if px==last_x and py==last_y and angle==last_heading then return end
      last_x,last_y,last_heading=px,py,angle
      if not visible(px,py) then
        for _,id in ipairs({"accuracy","halo","location","heading","headingEdge"}) do hud.remove(id) end
        return
      end
      if nav and nav.player_marker then
        nav.player_marker({x=px*u,y=py*u,radius=9*u,heading=angle,width=a*u,height=H*u,layer=10})
        return
      end
      -- Older clients with the stand-alone Lua files have no gradient renderer.
      dot("accuracy",px,py,23,{48,152,255,78},nil,9)
      dot("halo",px,py,12,pale,nil,10)
      dot("location",px,py,9,{55,146,255,255},nil,11)
      if angle then
        local dx,dy=math.cos(angle),math.sin(angle)
        local function arrow(id,length,r,w,col,layer)
          tri(id,px,py,length*dx,length*dy,r*dx-w*dy,r*dy+w*dx,r*dx+w*dy,r*dy-w*dx,col,layer)
        end
        arrow("headingEdge",28,10,10,pale,10)
        arrow("heading",24,11,7,{30,111,236,255},11)
      else
        hud.remove("headingEdge")
        hud.remove("heading")
      end
    end
    location(me)
    if visible(tx,ty) then
      local function marker(x,y)
        local sign=y<50 and 1 or -1
        tri("pinTail",x,y,-16,22*sign,16,22*sign,0,0,red,11)
        dot("pinDot",x,y+29*sign,18,red,pale,10)
        dot("pinHole",x,y+29*sign,6,{143,28,39,255},nil,12)
      end
      marker(tx,ty)
      if local_pin and state.mode~="move" then
        box("selected",tx-26,ty<50 and ty-4 or ty-51,math.min(52,a-tx+26),55,clear,12)
        click("selected",function() app.open("map",pin,(state.mode=="draft" or preview and pin~=active) and "draft" or "selected") end,
          function(e)
            local tip={x=tx*u+(e.dx or 0),y=ty*u+(e.dy or 0),dragged=true}
            if e.kind=="move" and inside("map",tip) then marker(tip.x/u,tip.y/u)
            else
              marker(tx,ty)
              if e.kind=="end" and inside("map",tip) then drop(tip) end
            end
          end)
      end
    end
    local title=short(M.name(me.zone),25)
    local badge=math.min(a-110,154+10*(utf8.len(title) or #title))
    box("zoneCard",18,20,badge,50,ink,12,13,edge)
    text("here",36,32,title,20,pale,true)
    text("current",18+badge-15,34,"Current zone",16,muted,false,"right")
    dot("compass",a-42,43,24,ink,edge,12)
    tri("north",a-42,43,0,-15,-9,2,9,2,{255,109,112,255})
    tri("south",a-42,43,-9,2,9,2,0,15,muted)
    click("compass",function() app.fit(not state.overview) end)
    local zoom_hint=input.on_touch and "Pinch to zoom" or "Scroll to zoom"
    local hint=state.mode=="move" and "Tap the new location" or local_pin and ("Drag pin · "..zoom_hint) or ("Tap to pin · "..zoom_hint)
    box("tip",18,H-55,260,40,ink,12,12,edge)
    text("mapHint",32,H-46,hint,17,pale)
  else
    if require("transit").aboard(me.zone) then
      local chart=map and map.kind=="no_map_needed" and map.zone==me.zone and map.origin
         and (map.px_per_unit or 0)>0
      local x=chart and a-249 or (a-330)/2
      local w=chart and 226 or 330
      if chart then
        local side=math.min(a-276,H-48)
        local k=map.px_per_unit
        hud.map("chart",{x=(a-258-side)/2*u,y=(H-side)/2*u,w=side*u,h=side*u,
          centre={x=(map.origin.x+256)/k,z=-(map.origin.y+256)/k},span=512,me=false,alpha=1,layer=5})
      end
      text("deck",x,28,"On board",22,pale,true)
      text("aboard",x,61,"Players and NPCs",16,teal)
      local list={}
      for _,e in ipairs(game.entities({kinds={"player","npc"}}) or {}) do
        if (e.kind=="player" or e.kind=="npc") and e.id and e.pos and e.targetable and not e.me
            and not e.hidden and e.name and e.name~="" then list[#list+1]=e end
      end
      table.sort(list,function(a,b)
        if a.distance==b.distance then return a.id<b.id end
        return a.distance<b.distance
      end)
      local page=math.max(1,math.min(state.deck_page or 1,math.ceil(#list/6)))
      for i=1,6 do
        local e=list[6*(page-1)+i]
        if not e then break end
        local y=102+(i-1)*61
        local id="near"..i
        button(id,x,y,w-67,48,short(e.name,14),function() app.locate(e) end,blue,pale,edge)
        text(id.."Kind",x+w-56,y+3,e.kind=="npc" and "NPC" or "Player",15,teal)
        text(id.."Dist",x+w-56,y+24,math.ceil(e.distance).." y",15,muted)
      end
      if #list==0 then text("deckEmpty",x,115,"No one in range",17,muted) end
      local function change(n) state.deck_page,state.deck_age=n,2 end
      if page>1 then button("deckPrev",x,H-61,98,44,"Prev",function()change(page-1)end) end
      if page*6<#list then button("deckNext",x+w-98,H-61,98,44,"Next",function()change(page+1)end) end
    else
      text("hint",a/2,H/2-13,"No owned map for this area",20,muted,false,"center")
    end
  end

  local function primary(id,label,fn,start,is_active)
    local x=left+(is_active and 98 or 0)
    local width=W-20-x
    local mid=x+width/2
    box(id,x,H-68,width,51,teal,10,12)
    text(id.."Label",mid+14,H-55,label,20,dark,true,"center")
    if start then
      local x=mid-(is_active and 39 or 32)
      line("startA",x,H-50,-8,16,2,dark)
      line("startB",x,H-50,8,16,2,dark)
      line("startC",x-8,H-34,8,-4,2,dark)
      line("startD",x+8,H-34,-8,-4,2,dark)
    elseif id=="find" then
      box("glass",mid-43,H-52,15,15,teal,11,7.5,dark)
      line("handle",mid-30,H-39,7,7,2,dark)
    else turn_icon(line,"directionsIcon",mid-61,H-43,false,dark) end
    click(id,fn)
  end
  local title=pin and short(pin.label or M.name(pin.zone),22) or "Where to?"
  if preview then
    local mode=state.guidance
    local travel=pin.travel or "walk"
    local current=active and active.zone==pin.zone and active.map==pin.map and active.x==pin.x and active.z==pin.z
      and (active.travel or "walk")==travel
    if current then button("stop",left,H-68,86,51,"End",app.end_in_panel,blue,red,edge) end
    local function options(m,steps,page) app.options(m,steps,page) end
    box("zones",left,65,211,44,clear,10)
    click("zones",function() app.picker() end)
    box("glass",left+1,78,14,14,ink,11,7,teal)
    line("handle",left+14,91,6,6,2,teal)
    text("label",left+29,76,short(title,16),19,pale,true)
    local modes=(nav and nav.home_points) and {"Walk","Chocobo","Crystal","Ship"} or {"Walk","Chocobo","Ship"}
    for i,label in ipairs(modes) do
      local key=label:lower()
      local chosen=key==travel
      local id="travel"..label
      local x=left+(i-1)*86
      box(id,x,109,80,49,chosen and {20,57,81,255} or blue,10,11,chosen and teal or edge)
      hud.image(id.."Icon",{x=(x+29)*u,y=112*u,w=22*u,h=22*u,path=key..".png",layer=13})
      text(id.."Label",x+40,134,label,15,chosen and teal or pale,true,"center")
      click(id,function() app.travel(key) end)
    end
    if view and view.path then
      link("steps",W-135,65,115,detail and "Overview" or "View steps",
        function() options(mode,not detail) end,teal,"right")
      local items=instructions(view,pin,detail)
      if view.estimate then
        local summary=estimate.label(view.estimate,false)
        text("estimate",left,162,summary,math.min(19,585/(utf8.len(summary) or #summary)),teal,true)
      end
      local count=3
      local pages=math.ceil(#items/count)
      local page=math.min(pages,state.page or 1)
      local height=#items<=3 and 54 or 44
      for i=1,count do
        local n=(page-1)*count+i
        local item=items[n]
        if not item then break end
        local y=187+(i-1)*height
        if i~=1 then rule("rowLine"..i,y) end
        dot("circle"..i,left+15,y+height/2,14,{23,58,78,255},edge)
        text("number"..i,left+15,y+height/2-10,tostring(n),16,teal,true,"center")
        text("step"..i,left+43,y+height/2-21,short(item.title,30),17,pale)
        text("sub"..i,left+43,y+height/2,short(item.sub,35),15,muted)
      end
      if pages>1 then
        if page>1 then link("prev",left,317,84,"Prev",function() options(mode,detail,page-1) end) end
        text("page",a+189,330,page.." / "..pages,16,muted,false,"center")
        if page<pages then link("next",W-114,317,94,"Next",function() options(mode,detail,page+1) end,teal,"right") end
      end
      rule("rule",H-169)
      text("guide",left,H-156,"Show during guidance",17,muted)
      for i,label in ipairs({"Arrow","Trail","Both"}) do
        local m=label:lower()
        button("mode"..label,left+(i-1)*116,H-122,106,42,label,
          function() options(m,detail,page) end,m==mode and {20,57,81,255} or blue,m==mode and teal or pale,m==mode and teal or edge)
      end
      primary("start",current and "Resume" or "Start",app.start,true,current)
    else
      text("status",left,180,view and view.status or "Finding path",20,gold,true)
      if not view or view.status=="Finding path" then
        text("calculating",left,207,"Calculating time and distance…",15,muted)
      end
      if view and view.at_stop then
        primary("start",current and "Resume" or "Start",app.start,true,current)
      end
      if view and view.zones then
        for i=2,math.min(6,#view.zones) do
          local ride=view.zones.rides and view.zones.rides[i-1]
          text("via"..i,left,169+i*32,(ride and ride.label.." to " or (i-1)..". ")..short(M.name(view.zones[i]),21),18,muted)
        end
      end
      if view and view.status=="Arrived" then
        local offset=current and 98 or 0
        button("done",left+offset,H-68,338-offset,51,"Done",app.close,teal,dark)
      end
    end
    return
  end
  local function action(id,x,y,w,label,fn,fg)
    button(id,left+x,y,w,47,label,fn,blue,fg or pale,edge)
  end
  local function saved(y)
    action("pins",175,y,163,"Saved pins",function() app.open("pins") end)
  end
  local function save_here(y,width)
    action("saveHere",0,y,width,"Save here",function() app.bookmark() end,teal)
  end
  local function origin(y)
    dot("fromDot",left+14,y+24,9,pale)
    dot("fromBlue",left+14,y+24,6,{54,142,255,255},nil,11)
    text("from",left+38,y,"Your location",16,muted)
    text("origin",left+38,y+22,short(M.name(me.zone),23),20,pale,true)
  end
  if not pin then
    rule("rule",75)
    origin(96)
    text("label",left,190,title,26,pale,true)
    text("hintLine",left,231,valid and "Tap the map to drop a pin, or search." or "Search for a destination.",17,muted)
    rule("bookmarksLine",284)
    text("bookmarks",left,305,"Bookmarks",17,muted)
    save_here(338,163)
    saved(338)
    if state.notice then text("saveNotice",left,401,short(state.notice,31),17,teal) end
    primary("find","Search",function() app.picker() end)
    return
  end
  local editing=state.mode=="move" or state.mode=="remove"
  if not editing then
    action("zones",0,76,163,"Search",function() app.picker() end,teal)
    saved(76)
  end
  origin(144)
  dot("toDot",left+14,232,10,red)
  tri("toTail",left+14,249,-9,-14,9,-14,0,0,red,11)
  dot("toHole",left+14,232,4,dark,nil,12)
  text("to",left+38,205,"Destination",16,muted)
  text("label",left+38,227,title,21,pale,true)
  local hint
  if state.mode=="move" then hint="Tap the new location"
  elseif state.mode=="remove" then hint="Remove pin and end route?"
  elseif pin and pin.x then hint=("%s   (%d, %d)"):format(short(M.name(pin.zone),16),math.floor(pin.x),math.floor(pin.z))
  elseif pin then
    local hops=require("routes").zones(me.zone,pin.zone,game.zone_lines())
    hint=hops and hops[3] and "Via "..M.name(hops[2]) or "To the zone entrance"
  end
  if state.previous_line then hint="Updating route..."
  elseif state.previous and view and view.status then hint=view.status end
  if state.notice then text("saveNotice",left+38,258,short(state.notice,29),17,teal)
  else text("hintLine",left+38,258,short(hint,29),17,muted) end
  local danger={255,152,159,255}
  if editing then
    action("cancel",0,310,163,"Cancel",back)
    if state.mode=="remove" then
      action("confirm",175,310,163,"Remove",function() app.remove(true) end,danger)
    end
    return
  end
  local movable=valid and pin.x and pin.zone==me.zone
  local width=movable and 106 or pin.x and 163 or 338
  if pin.x then
    action("rename",0,302,width,"Rename",function() app.picker(pin) end)
    if movable then action("move",116,302,width,"Move",function() app.open("map",pin,"move") end) end
  end
  local function last(id,label,fn,colour) action(id,338-width,302,width,label,fn,colour) end
  if state.mode=="draft" then last("cancel","Clear",back,danger)
  elseif state.previous then last("cancel","Undo",function() app.relocate(state.previous,true) end)
  elseif pin.x then last("remove","Remove",function() app.open("map",pin,"remove") end,danger)
  elseif active then last("stop","End route",app.end_in_panel,danger) end
  rule("bookmarksLine",370)
  save_here(392,pin.x and 163 or 338)
  if pin.x then action("savePin",175,392,163,"Save pin",function() app.bookmark(pin) end,teal) end
  primary("directions","Directions",function() app.preview(pin) end)
end
return M
