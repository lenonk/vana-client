-- Never join coordinates across zones. Each crossing supplies the next map's
-- arrival point. Only the loaded leg has a terrain-checked distance.
local data=require("travel_data")
local M={}

local function crossing(from,to,x,z)
  local row=data.exits[from]
  if not row then return end
  local best,index
  for i=1,#row,5 do
    if row[i]==to then
      local d=(row[i+1]-x)^2+(row[i+2]-z)^2
      if not best or d<best then best,index=d,i end
    end
  end
  if best then return math.sqrt(best),row[index+3],row[index+4] end
end

function M.remaining(view,pin,foot,ride)
  local zones,d=view.zones,view.distance
  if not d or not zones then return end
  local chocobo=pin.travel=="chocobo"
  local walking,riding=0,0
  local function add(zone,length)
    if chocobo and data.mounts[zone] then riding=riding+length else walking=walking+length end
  end
  local function summary(scope)
    local seconds
    if (walking==0 or foot and foot>0) and (riding==0 or ride and ride>0) then
      seconds=math.ceil((walking>0 and walking/foot or 0)+(riding>0 and riding/ride or 0))
    end
    return {yalms=math.ceil(walking+riding),seconds=seconds,scope=scope,mounted=riding>0}
  end
  add(zones[1],d)
  if zones.stop then return summary("to stop") end
  if #zones==1 then return summary(chocobo and riding==0 and "on foot" or "to pin") end
  local leg=summary("this zone")
  local last=view.path and view.path[#view.path]
  if not last or zones.rides and next(zones.rides) then return leg end
  local x,z=last.x,last.z
  for i=1,#zones-1 do
    local length,ax,az=crossing(zones[i],zones[i+1],x,z)
    if not length then return leg end
    -- The first approach is already included in view.distance.
    if i>1 then add(zones[i],length) end
    x,z=ax,az
  end
  if pin.x and pin.z then add(zones[#zones],math.sqrt((pin.x-x)^2+(pin.z-z)^2)) end
  return summary(chocobo and riding==0 and "trip on foot" or "trip")
end

function M.time(s)
  if s>=3600 then return ("%dh %02dm"):format(s//3600,(s//60)%60) end
  if s>=60 then return ("%dm %02ds"):format(s//60,s%60) end
  return s.."s"
end

function M.refresh(view,pin)
  if not view or not view.distance then return end
  local foot,ride
  if nav and nav.travel_speeds then foot,ride=nav.travel_speeds() end
  if view.estimate and view.foot==foot and view.rideSpeed==ride and view.travel==pin.travel then return end
  view.foot,view.rideSpeed,view.travel=foot,ride,pin.travel
  view.estimate=M.remaining(view,pin,foot,ride)
  return true
end

function M.label(trip,compact)
  local time=trip.seconds and ("~"..M.time(trip.seconds).." · ") or ""
  local distance=trip.yalms..(compact and " y" or trip.yalms==1 and " yalm" or " yalms")
  if compact and (trip.scope=="trip" or trip.scope=="to pin") then return time..distance end
  return time..distance.." · "..trip.scope
end

return M
