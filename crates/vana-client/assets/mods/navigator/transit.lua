-- Optional transfers between walking legs. The player buys tickets, boards and
-- teleports. Only actual zone changes advance the route. No timers or automation.
-- Departure reference: LandSandBoat/server 736fc75d, scripts/zones/* (departures
-- gates, dock timekeepers, Kazham berth), scripts/globals/transport.lua and
-- data/enums/key_item.yaml. Servers can change service, fares and schedules.
local links=require("links")
local M={}
local ports={}
-- Port zone.yaml dock boundaries identify the ship interiors in the zone RID.
local function service(from,to,x,y,z,pass,boundary)
  ports[from]=ports[from] or {}
  table.insert(ports[from],{to=to,x=x,y=y,z=z,pass=pass,boundary=boundary,
    label=(pass==8 or pass==9) and "Airship" or "Ferry"})
end
service(232,246,-19,-8,27,8,369)
service(236,246,-62,1,-8,8,315)
-- Aim at Honorio, not the approximate position in the door script's comment.
service(240,246,220.671,-5.898,114.196,8,416)
service(250,246,-4,-3,14,9,512)
service(246,232,-76,8,54,8,474)
service(246,236,-61,7,-54,8,475)
service(246,240,3,7,-54,8,476)
service(246,250,-12,8,54,9,477)
service(248,249,17.98,-2.39,-58.8)
service(249,248,7.06,-2.36,2.49)
service(249,50,7.06,-2.36,2.49,781)
service(50,249,-12.08,2,-143.37)
service(50,53,12.08,2,143.39)
service(53,50,10.05,2,-103.45)
local passes={[8]="Airship Pass required",[9]="Kazham pass required",[781]="Boarding Permit required"}
local aboard={[46]=true,[47]=true,[58]=true,[59]=true,[220]=true,[221]=true,[223]=true,
  [224]=true,[225]=true,[226]=true,[227]=true,[228]=true}

-- Collect the itinerary once. Transfer edges are identified by their departure
-- index, so the preview never draws a walk through water or between crystals.
local function itinerary(last)
  local path={rides={}}
  local count=last.depth+1
  while last do
    path[count]=last.zone
    if last.ride then
      path.rides[count-1]=last.ride
      path.landing=path.landing or last.zone
    end
    last,count=last.prev,count-1
  end
  return path
end

local function search(from,to,lines,blocked,connections,keys)
  local live={}
  for _,line in ipairs(lines) do live[line.name:sub(1,4)]=true end
  local queue,head,seen={{zone=from,depth=0}},1,{[from]=true}
  while head<=#queue do
    local node=queue[head]
    head=head+1
    if node.zone==to then return itinerary(node) end
    local function push(zone,ride)
      if seen[zone] or node.zone==from and blocked[zone] then return end
      seen[zone]=true
      queue[#queue+1]={zone=zone,ride=ride,prev=node,depth=node.depth+1}
    end
    for _,ride in ipairs(connections[node.zone] or {}) do
      if not ride.pass or not keys or keys[ride.pass] then push(ride.to,ride) end
    end
    local row=links[node.zone] or {}
    for i=1,#row,2 do
      if node.zone~=from or live[row[i]] then push(row[i+1]) end
    end
  end
end

-- One nearest registered departure per zone. Any registered destination can
-- be reached directly, so there is never a reason to chain two teleports.
local function crystals(me,goal,points)
  local zones,nearest,exit={}, {}, {}
  local function distance(a,b)
    return (a.x-b.x)^2+(a.z-b.z)^2
  end
  for _,p in ipairs(points) do
    local z=p.zone
    if not nearest[z] then zones[#zones+1]=z end
    if not nearest[z] or z==me.zone and distance(p,me.pos)<distance(nearest[z],me.pos) then nearest[z]=p end
    if not exit[z] or z==goal.zone and goal.x and distance(p,goal)<distance(exit[z],goal) then exit[z]=p end
  end
  if #zones<2 then return end
  local expanded=false
  -- Expand the network only once, when the first reachable departure is known.
  return setmetatable({},{__index=function(_,z)
    local p=nearest[z]
    if not p or expanded then return end
    expanded=true
    local out={}
    for _,other in ipairs(zones) do
      if other~=z then
        out[#out+1]={to=other,x=p.x,y=p.y,z=p.z,label="Home Point",arrival=exit[other]}
      end
    end
    return out
  end})
end

-- Windurst has a public entrance (_6o5) before the ticket counter (_6o6).
-- Approach each door from the walkable side. The dock point is the safe
-- position just off berth 416. Jeuno's return doors are _6ug and _6uf.
local entrance={x=203.7,y=-6.25,z=128.3,label="Departures",prompt="Enter departures"}
local counter={x=220.671,y=-5.898,z=114.196,label="Ticket agent",prompt="Get ticket"}
local berth={x=229.228,y=-2.523,z=74.884,label="Airship dock",prompt="Board Airship"}
local arrivals={x=-13,y=8,z=-60,label="Arrivals",prompt="Enter arrivals"}
local concourse={x=-13,y=8,z=-40,label="Arrivals exit",prompt="Exit arrivals"}

local windIn={x=211.45,y=-6.25,z=97.86,label="Arrivals",prompt="Enter arrivals"}
local windOut={x=196.25,y=-6.25,z=113.1,label="Arrivals exit",prompt="Exit arrivals"}
local windBack={x=206.65,y=-6.25,z=125.25,label="Departures exit",prompt="Exit departures"}
local jeunoBack={x=3,y=8,z=-40,label="Departures exit",prompt="Exit departures"}
local jeunoEnter={x=3,y=8,z=-36,label="Departures",prompt="Enter departures"}
local jeunoDock={x=16,y=12,z=-117,label="Airship dock",prompt="Board Airship"}
local deck={label="Airship",prompt="Ride Airship",aboard=true}

-- Gate crossings can change the target without a zone change. Derive the
-- current section from the player's position so reopening needs no timer.
function M.stop(me,pin,ride)
  if ride and ride.boundary and nav and nav.sub_area and nav.sub_area()==ride.boundary then return deck end
  local p=me.pos
  local boarding=ride and ride.label=="Airship"
  if me.zone==240 then
    -- Both Windurst doors face diagonally along the x - z axis.
    local along,across=p.x-p.z,p.x+p.z
    local dock=p.x>205 and p.x<270 and p.z>48 and p.z<116 and p.y> -9 and along>108.64
    local hall=along>78.38 and along<=108.64 and math.abs(across-331.94)<11
    if boarding and ride.to==246 then
      if dock then return berth end
      if hall then return counter end
      return entrance
    end
    -- A new walking route can start inside the terminal, even if Navigator
    -- never saw the flight. Don't send the player back through ticket control.
    if pin.zone~=240 then
      if dock and along>110.76 then return windIn end
      if along>80.35 and along<=110.76 and math.abs(across-309.31)<10 then return windOut end
      if hall then return windBack end
    end
  elseif me.zone==246 then
    local inside=p.x> -32 and p.x<23 and p.z< -38.2 and p.z> -140 and p.y>=6 and p.y<14
    local departures=inside and p.z>= -58 and math.abs(p.x-3)<7
    if boarding and ride.to==240 then
      if inside and p.z< -58 then return jeunoDock end
      if departures then return ride end
      if not inside then return jeunoEnter end
    end
    if inside and pin.zone~=246 then
      if p.z< -58 then return arrivals end
      if departures then return jeunoBack end
      if math.abs(p.x+13)<7 then return concourse end
    end
  end
  return ride
end

function M.prompt(stop)
  return stop.prompt or (stop.label=="Home Point" and "Use Home Point" or "Board "..stop.label)
end

-- A booth or crystal can occupy its own coordinates. Give the walking search
-- several nearby feet positions on the same floor with a clear view of the stop.
local function visible(p,stop)
  return math.abs(p.y-stop.y)<2 and not game.raycast(
    {x=p.x,y=p.y-1.2,z=p.z},{x=stop.x,y=stop.y-1.2,z=stop.z})
end

function M.at_stop(p,stop)
  local threshold=stop.prompt and stop~=counter and 1.6 or 3
  return (p.x-stop.x)^2+(p.z-stop.z)^2<threshold^2 and visible(p,stop)
end

function M.approaches(stop)
  local goals={}
  local function add(x,z)
    local y=game.floor(x,z,stop.y)
    if not y then return end
    local target={x=x,y=y,z=z}
    if visible(target,stop) then goals[#goals+1]=target end
  end
  add(stop.x,stop.z)
  local radius=stop.prompt and stop~=counter and 0.75 or 2
  for i=0,7 do
    local angle=i*math.pi/4
    add(stop.x+radius*math.cos(angle),stop.z+radius*math.sin(angle))
  end
  return goals
end

function M.aboard(zone) return aboard[zone] end

function M.plan(me,pin,lines,blocked)
  local network,keys=ports,{}
  if pin.travel=="crystal" then
    local points=nav and nav.home_points and nav.home_points()
    if not points then return nil,"Checking Home Points" end
    network=crystals(me,pin,points)
    if not network then return nil,"No registered pair" end
  else
    for _,id in ipairs(game.key_items()) do keys[id]=true end
  end
  local path=search(me.zone,pin.zone,lines,blocked,network,keys)
  if path and path.landing then return path end
  if pin.travel=="ship" then
    local possible=search(me.zone,pin.zone,lines,blocked,ports)
    if possible then
      for i=1,#possible-1 do
        local leg=possible.rides[i]
        if leg and leg.pass and not keys[leg.pass] then return nil,passes[leg.pass] end
      end
    end
  end
  if path then return nil,"Walking is more direct" end
  return nil,"No known connection"
end

return M
