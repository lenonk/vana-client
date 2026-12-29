local Guide = require("guide")
local panel = require("panel")
local pointer = require("pointer")
local walk = require("walk")
local state, guide, view, screen_key, pending
local transit=require("transit")
local estimate=require("estimate")
local deck,refresh

local function map_here(me)
  if transit.aboard(me.zone) then
    local ok,map=pcall(game.map)
    if ok then return map end
    return nil
  end
  return game.map()
end
local elapsed, near, dismissed = 0,false,false
local sampled,suspended
-- nil follows an active destination, false means the player chose Back.
local directions
local app={}

-- Only publish a changed field guide. Map browsing and previews never replace the live route.
local published
local function publish(zone,pin)
  if not nav or not nav.minimap then return end
  local active=pin and view or nil
  if published and published.zone==zone and published.view==active and published.pin==pin then return end
  nav.minimap(zone,active,pin,storage.character.pins)
  published={zone=zone,view=active,pin=pin}
end

local function finish_route()
  if nav and nav.cancel then nav.cancel() end
  guide,view,near,dismissed,sampled=nil,nil,false,false,nil
end

function app.open(tab, pin, mode, page)
  published=nil
  panel.reset()
  pending=nil
  local map=state and state.tab=="map" and tab=="map" and state
  state=tab and {tab=tab,pin=pin,mode=mode,page=page or 1}
  if map then state.camera,state.overview=map.camera,map.overview end
  -- A request is not a visible panel. Claim the screen only after a successful draw.
  if not state and nav and nav.visible then nav.visible(false) end
  screen_key=nil
  hud.clear()
  pointer.clear()
end

local function same(a,b)
  return a and b and a.zone==b.zone and a.map==b.map and a.x==b.x and a.z==b.z and a.label==b.label
end

local function same_route(a,b)
  return same(a,b) and (a.travel or "walk")== (b.travel or "walk")
end

-- Walk and Chocobo use identical terrain. Comparing times must not throw
-- away a checked path or change the active mode before Start.
local function same_path(a,b)
  local function land(pin) return not pin.travel or pin.travel=="walk" or pin.travel=="chocobo" end
  return same_route(a,b) or same(a,b) and land(a) and land(b)
end

local function forget(pin,remove_bookmark)
  local list=storage.character.pins or {}
  for i,item in ipairs(list) do
    if same(pin,item) and (remove_bookmark or not item.bookmark) then table.remove(list,i) return end
  end
end

local function save(pin)
  published=nil
  local s=storage.character
  s.pins=s.pins or {}
  local used={}
  for i,old in ipairs(s.pins) do
    if old.zone==pin.zone and old.map==pin.map then
      used[old.label]=true
      if old.label==pin.label and (same(old,pin) or not old.bookmark and not pin.bookmark) then
        if not old.bookmark or pin.bookmark then s.pins[i]=pin end
        return
      end
    end
  end
  local base,n=pin.label,2
  while used[pin.label] do
    pin.label=base.." ("..n..")"
    n=n+1
  end
  table.insert(s.pins,1,pin)
end

-- A temporary deck target never replaces the saved, cross-zone trip.
function app.active()
  return deck or storage.character.destination
end

function app.locate(entity)
  local me=game.player()
  if not me or not transit.aboard(me.zone) then return end
  local p=entity.pos
  deck={zone=me.zone,x=p.x,y=p.y,z=p.z,label=entity.name,entity=entity.id}
  refresh=0
  finish_route()
  app.open(nil)
end

function app.go(pin,tab)
  if not deck or pin then
    directions=nil
    storage.character.destination=pin
  end
  deck=nil
  finish_route()
  -- Reset the camera on End without briefly closing the map and releasing input.
  state=nil
  app.open(tab)
end

function app.end_in_panel()
  app.go(nil,"map")
end

function app.place(pin)
  forget(storage.character.destination)
  save(pin)
  app.go(pin)
end

-- Start commits a new destination. Preview uses the same Guide and worker as
-- live navigation, so starting a confirmed leg doesn't launch a second search.
function app.preview(pin,mode,cached)
  directions=nil
  if not guide or not same_path(guide.pin,pin) then
    if guide and guide.path and same_route(guide.pin,storage.character.destination) then
      suspended=guide
      suspended.search,suspended.repair=nil,nil
    end
    if guide then finish_route() end
    guide=cached or Guide.new(pin)
  end
  app.open("map",pin,"preview")
  state.guidance=mode or storage.character.guidance or "both"
  state.steps=false
end

-- The active destination owns Resume. Cache an unstarted preview only when no route is active.
function app.close()
  if state and state.mode=="preview" then
    directions={pin=state.pin,guidance=state.guidance,steps=state.steps,page=state.page,
                camera=state.camera,overview=state.overview}
    local active=storage.character.destination
    if not active then
      directions.cached=guide
      guide,view=nil,nil
    elseif not same_route(state.pin,active) then
      directions=nil
    end
  end
  app.open(nil)
end

function app.reopen(route)
  if deck then app.open("map") return end
  local active=storage.character.destination
  local saved=directions
  if saved and (not active or same(saved.pin,active)) then
    app.preview(saved.pin,saved.guidance,saved.cached)
    if not active then state.steps,state.page=saved.steps,saved.page end
    state.camera,state.overview=saved.camera,saved.overview
  elseif active and (route or saved~=false) then
    app.preview(active)
  else
    app.open("map")
  end
end

function app.back()
  directions=false
  if same(state.pin,storage.character.destination) then app.open("map")
  else app.open("map",state.pin,"draft") end
end

function app.relocate(pin,undo)
  directions=nil
  local previous=storage.character.destination
  local line=state.previous_line or state.view
  forget(previous)
  save(pin)
  storage.character.destination=pin
  finish_route()
  app.open("map",pin,"selected")
  state.previous_line=line
  if not undo then state.previous=previous end
end

function app.viewport(camera)
  state.camera=camera
  screen_key=nil
end

function app.fit(overview)
  state.camera=nil
  state.overview=overview
  screen_key=nil
end

function app.options(mode,steps,page)
  state.guidance,state.steps,state.page=mode,steps,page or 1
  screen_key=nil
end

function app.travel(mode)
  if not state or not state.pin or (state.pin.travel or "walk")==mode then return end
  local candidate={}
  for k,v in pairs(state.pin) do candidate[k]=v end
  candidate.travel,candidate.landing,candidate.onFoot=mode,nil,nil
  app.preview(candidate,state.guidance)
end

function app.start()
  if not state or state.mode~="preview" or not state.view then return end
  local zones=state.view.zones
  if not state.view.path and not state.view.at_stop then return end
  local pin=state.pin
  if zones and zones.landing then pin.landing=zones.landing end
  if pin.x and not same(storage.character.destination,pin) then
    forget(storage.character.destination)
    save(pin)
  end
  storage.character.guidance=state.guidance
  storage.character.destination=pin
  near,dismissed=false,false
  app.close()
end

function app.remove(on_map)
  forget(storage.character.destination,true)
  app.go(nil)
  if on_map then app.open("map") end
end

function app.delete_saved(index)
  local removed=table.remove(storage.character.pins,index)
  if same(removed,storage.character.destination) then app.go(nil) end
  app.open("pins")
end

function app.keep()
  dismissed=true
  screen_key=nil
end

function app.bookmark(pin)
  local me=game.player()
  if not me or not me.pos then return end
  if not pin then
    local map=map_here(me)
    pin={zone=me.zone,x=me.pos.x,y=me.pos.y,z=me.pos.z,
         map=map and map.zone==me.zone and map.number or nil,label=panel.name(me.zone)}
  end
  app.picker(pin,nil,true)
end

function app.picker(pin,entry,saving)
  if nav and nav.picker then
    local ids,nearby=panel.ids()
    local ok,shown=pcall(nav.picker,ids,nearby,pin and pin.label or nil,entry,saving)
    if ok and shown then
      pending={pin=pin,saving=saving}
      return
    end
  end
  if pin then
    if saving then
      local label=pin.label or panel.name(pin.zone)
      save({zone=pin.zone,x=pin.x,y=pin.y,z=pin.z,map=pin.map,label=label,bookmark=true})
      chat.add("GPS: Saved "..label.." (use //gps save <name> for a custom name).")
      if state then app.open("pins") end
    else
      chat.add("GPS: Use //gps save <name> to name a pin on desktop.")
    end
  else
    app.open("zones")
  end
end

local function poll_choice()
  if not pending then return end
  local zone,text,objective=nav.choice()
  if not zone then return end
  local pin,saving=pending.pin,pending.saving
  pending=nil
  if objective then
    app.preview(objective)
  elseif zone==-2 then
    chat.add("Navigator: That destination is no longer available.")
  elseif zone>0 then
    app.open("map",{zone=zone,label=panel.name(zone)},"draft")
  elseif zone==0 and pin and text~="" then
    local renamed={zone=pin.zone,x=pin.x,y=pin.y,z=pin.z,map=pin.map,label=text}
    if saving then
      renamed.bookmark=true
      save(renamed)
      if state then
        if state.pin==pin and state.mode=="draft" then state.pin=renamed end
        state.notice="Saved "..renamed.label
        screen_key=nil
      end
    elseif same(pin,storage.character.destination) then
      app.place(renamed)
      app.open("map",renamed,"selected")
    else app.open("map",renamed,"draft") end
  end
end

-- Other guides can provide a single objective without depending on the map editor.
local function coordinate(n)
  return type(n)=="number" and math.abs(n)<32768
end
mods.provide("destination",function(pin)
  if type(pin)~="table" or not coordinate(pin.zone) or pin.zone%1~=0 or pin.zone<=0
    or not res.zone(pin.zone) or not coordinate(pin.x) or not coordinate(pin.z)
    or (pin.y~=nil and not coordinate(pin.y)) or (pin.map~=nil and not coordinate(pin.map))
    or (pin.label~=nil and (type(pin.label)~="string" or #pin.label>80)) then return false end
  local y=pin.y
  if y==nil then
    local me=game.player()
    if me and me.pos and me.zone==pin.zone then
      y=game.floor(pin.x,pin.z,me.pos.y)
      if y==nil then return false end
    end
  end
  app.go({zone=pin.zone,x=pin.x,y=y,z=pin.z,map=pin.map,label=pin.label or panel.name(pin.zone)})
  return true
end)

commands.register("gps",function(cmd,...)
  local me=game.player()
  if not me then return end
  local what,name=(cmd or ""):lower(),table.concat({...}," ")
  if what=="" then
    if state then app.close() else app.reopen() end
  elseif what=="clear" then app.go(nil)
  elseif what=="zones" then app.open("map") app.picker()
  elseif what=="pins" then app.open("pins")
  elseif what=="zone" then
    for _,pin in ipairs(panel.zones()) do
      if pin.zone==tonumber(name) or pin.label:lower()==name:lower() then app.go(pin) return end
    end
    chat.add("GPS: No exact match. Try //gps zones.")
  elseif what=="save" and name~="" and #name<=64 then
    local p=me.pos
    save({zone=me.zone,x=p.x,y=p.y,z=p.z,map=(game.map() or {}).number,label=name,bookmark=true})
    chat.add("GPS: Saved "..name..".")
    if state then app.open("pins") end
  elseif what=="go" then
    for _,pin in ipairs(storage.character.pins or {}) do
      if pin.label:lower()==name:lower() then app.go(pin) return end
    end
    chat.add("GPS: No matching pin. Try //gps pins.")
  else chat.add("//gps | zones | zone <name> | pins | save <name> | go <name> | clear") end
end)

local function reset()
  deck=nil
  if state and state.mode=="preview" then app.close() end
  if directions then
    directions.cached,directions.camera,directions.page=nil,nil,1
  end
  suspended=nil
  finish_route()
  app.open(nil)
end
events.on("zone_change",reset)
if input.on_touch then input.on_touch(panel.touch) end
local function frame(dt)
  local me,info=game.player(),game.info()
  local available=me and me.pos and me.zone and not (info.event or info.menu_open or info.chat_open)
  local requested,entry
  if nav and nav.drawer then requested,entry=nav.drawer(not not available) end
  if not available then
    -- Menus, chat and cutscenes hide guidance without invalidating this zone's route.
    if screen_key or state then app.close() sampled=nil end
    return
  end
  if requested and not state then
    if entry then app.open("map") app.picker(nil,entry)
    else app.reopen() end
  end
  panel.run_tap()
  poll_choice()
  local s=hud.screen()
  local u=math.min(s.width/1024,s.height/540)
  if u<=0 then
    if state and nav and nav.visible then
      nav.visible(false)
      state.presented,screen_key=nil,nil
    end
    return
  end
  -- The host reports hit rectangles from the last rendered frame. Don't trap
  -- input if a mode change or a missing surface prevents the panel appearing.
  if state and state.presented and not pending then
    local close=hud.bounds("close")
    if close and close.w>0 and close.h>0 then
      state.misses=0
    else
      state.misses=(state.misses or 0)+1
      if state.misses>=3 then
        app.close()
        chat.add("Navigator: Could not open the map. Try opening it again.")
        return
      end
    end
  end
  if deck then
    refresh=refresh-dt
    if refresh<=0 then
      refresh=0.75
      local e=game.entity(deck.entity)
      if not e or e.hidden or not e.targetable or not e.pos or e.name~=deck.label or me.zone~=deck.zone then
        deck=nil
        finish_route()
        screen_key=nil
      elseif walk.distance(e.pos,deck)>2 or math.abs(e.pos.y-deck.y)>1.5 then
        deck.x,deck.y,deck.z=e.pos.x,e.pos.y,e.pos.z
        finish_route()
        screen_key=nil
      end
    end
  end
  local pin=app.active()
  local map=(state or pin and pin.map) and map_here(me)
  if state and state.pin and state.pin.zone==me.zone and state.pin.map and map and map.number~=state.pin.map then
    app.open("map")
    state.camera=nil
  end
  local preview=state and state.mode=="preview"
  if suspended and not preview then
    if same_route(suspended.pin,pin) then
      finish_route()
      guide=suspended
    end
    suspended=nil
  end
  local target=preview and state.pin or pin
  if guide then
    if same_path(guide.pin,target) then guide.pin=target else finish_route() end
  end
  -- The regular map follows the active guide too. Only Directions previews a different pin.
  if state and state.tab=="map" and (preview or pin) and not panel.touching() then
    guide=guide or Guide.new(preview and state.pin or pin)
    local pos=me.pos
    local last=state.from
    local retry=guide.retry or guide.retry_join
    local moved=not last or walk.distance(pos,last)>1.5 or math.abs(pos.y-last.y)>1
    if moved or guide.search or (retry and os.clock()>=retry) or guide:changed_stop(me) then
      local old=state.view
      view=guide:update(me)
      state.view=view
      if not guide.search then state.previous_line=nil end
      state.from={x=pos.x,y=pos.y,z=pos.z}
      if moved or not old or old.path~=view.path or old.leg~=view.leg or old.status~=view.status or old.first~=view.first
          or math.floor(old.distance or 0)~=math.floor(view.distance or 0) then
        screen_key=nil
      end
    end
  end
  if preview and estimate.refresh(state.view,state.pin) then screen_key=nil end
  local close=pin and not deck and pin.x and pin.zone==me.zone and (not pin.map or map and map.number==pin.map)
    and walk.distance(me.pos,pin)<=4 and (not pin.y or math.abs(me.pos.y-pin.y)<1.5)
  if close and not near then near=walk.reaches(me.pos,pin) end
  if not close then near,dismissed=false,false end
  local arrive=near and not dismissed
  local key=table.concat({s.width,s.height,s.ui_scale,s.text_em or 0,me.zone,map and map.number or 0,
                         map and map.kind or "-",tostring(arrive)},":")
  if state and transit.aboard(me.zone) and state.tab=="map" and not panel.touching() then
    state.deck_age=(state.deck_age or 0)+dt
    if state.deck_age>=2 then state.deck_age,screen_key=0,nil end
  end
  if key~=screen_key then
    hud.clear()
    pointer.clear()
    panel.show(me,s,u,state,app,arrive,map or false)
    if state and not state.presented and nav and nav.visible then
      state.presented=true
      nav.visible(true)
    end
    screen_key=key
  end
  if state then
    if not pin then publish(me.zone,nil) end
    panel.update_location(me)
    return
  end
  if arrive or not pin then publish(me.zone,pin) return end
  guide=guide or Guide.new(pin)
  elapsed=elapsed+dt
  local moved=not sampled or walk.distance(me.pos,sampled)>0.08 or math.abs(me.pos.y-sampled.y)>0.1
  if not view or not sampled or guide.search or guide.zone~=me.zone
      or (elapsed>=0.12 and (moved or guide.retry or guide.retry_join or guide:changed_stop(me))) then
    sampled={x=me.pos.x,y=me.pos.y,z=me.pos.z}
    view=guide:update(me)
    elapsed=0
  end
  estimate.refresh(view,pin)
  publish(me.zone,pin)
  pointer.show(me,pin,view,panel.name,s,u,storage.character.guidance)
end

events.on("frame",function(dt)
  local ok,problem=pcall(frame,dt)
  if ok then return end
  if not state then error(problem,0) end
  -- A broken map or failed UI element must not leave a transparent touch layer.
  app.close()
  chat.add("Navigator: Could not open the map. Your route is saved.")
  print("Navigator panel error: "..tostring(problem))
end)
