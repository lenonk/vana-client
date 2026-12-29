local routes = require("routes")
local walk = require("walk")
local transit = require("transit")
local Guide = {}
Guide.__index = Guide

function Guide.new(pin)
  return setmetatable({pin=pin}, Guide)
end

function Guide:plan(me)
  local here, pin = me.pos, self.pin
  if nav and nav.cancel then nav.cancel() end
  self.zone, self.start = me.zone, {x=here.x,y=here.y,z=here.z}
  self.path, self.search, self.retry, self.index = nil, nil, nil, 1
  self.progress,self.repair,self.detour,self.retry_join=nil,nil,nil,nil
  self.ride,self.stop=nil,nil
  if transit.aboard(me.zone) and pin.zone~=me.zone then
    self.zones,self.status=nil,"In transit"
    return
  end
  local lines = game.zone_lines()
  if pin.landing==me.zone then pin.onFoot=true end
  if (pin.travel=="ship" or pin.travel=="crystal") and not pin.onFoot and pin.zone~=me.zone then
    self.zones,self.status=transit.plan(me,pin,lines,self.blocked)
    if not self.zones then
      if self.status=="Checking Home Points" then
        self.waiting=self.waiting or os.clock()
        if os.clock()-self.waiting<4 then self.retry=os.clock()+0.5
        else self.status="Home Points unavailable" end
      elseif pin.landing and self.status:match("required$") then
        -- The character's key items can arrive after the zone change.
        self.retry=os.clock()+2
      end
      return
    end
    self.ride=self.zones.rides[1]
  else
    self.zones = routes.zones(me.zone, pin.zone, lines, self.blocked)
  end
  if self.zones then
    self.stop=transit.stop(me,pin,self.ride)
    self.zones.stop=self.stop
    -- A docked airship is still in the port. Its floor may still be loading.
    if self.stop and self.stop.aboard then
      self.status=transit.prompt(self.stop)
      return
    end
  end
  if not game.floor(here.x, here.z, here.y) then
    self.status = "Waiting for ground"
    self.retry = os.clock() + 0.5
    return
  end
  if not self.zones then
    self.status = next(self.blocked) and "No walkable exit found" or "No known exit"
    self.retry = os.clock() + 8
    return
  end
  local goals = {pin}
  if self.stop then
    if transit.at_stop(here,self.stop) then
      self.status=transit.prompt(self.stop)
      self.retry=os.clock()+2
      return
    end
    goals=transit.approaches(self.stop)
  elseif self.zones[2] then
    goals = routes.exits(me.zone, self.zones[2], lines)
  elseif not pin.x then
    self.status = "Arrived"
    return
  elseif pin.y == nil then
    local y = game.floor(pin.x, pin.z, here.y)
    if not y then
      self.status, self.retry = "No walkable path found", os.clock() + 8
      return
    end
    goals = {{x = pin.x, y = y, z = pin.z, tolerance = pin.tolerance}}
  end
  self.status = "Finding path"
  self.search = walk.search(self.start, goals)
end

-- Project onto edges, not grid samples. The cursor is distance along a checked leg.
-- The short window keeps adjacent arms of a hairpin separate while walking normally.
local function sample(a,b,f)
  if f<=0.00001 then return a end
  if f>=0.99999 then return b end
  return {x=a.x+(b.x-a.x)*f,y=a.y+(b.y-a.y)*f,z=a.z+(b.z-a.z)*f,
          remaining=a.remaining+(b.remaining-a.remaining)*f}
end

local function projection(p,a,b,limit)
  local x,z=b.x-a.x,b.z-a.z
  local d=x*x+z*z
  local f=d>0 and ((p.x-a.x)*x+(p.z-a.z)*z)/d or 1
  if limit and a.remaining>limit and a.remaining>b.remaining then
    f=math.max(f,(a.remaining-limit)/(a.remaining-b.remaining))
  end
  return sample(a,b,math.max(0,math.min(1,f)))
end

local function nearest(track,p)
  local path=track.path
  local best,index,dist=nil,nil,math.huge
  local start=track.index
  for i=start,#path-1 do
    if best and dist<2.5 and best.remaining-path[i].remaining>10 then break end
    local q=projection(p,path[i],path[i+1],track.progress)
    local d=walk.distance(p,q)
    if d<dist and math.abs(q.y-p.y)<=2.5 then
      best,index,dist=q,i,d
    end
  end
  if index and index+1<#path and best==path[index+1] then index=index+1 end
  return best,index,dist
end

-- Choose a continuous point ahead along the leg for ordinary drift. At the edge of
-- reach, slide back to the perpendicular instead of going back to an earlier node.
local function entry(track,p,q,i,d)
  if not q or d>6 then return end
  local path=track.path
  local lead=math.min(4,(6-d)*1.6)
  local stop=q.remaining-lead
  for _,turn in ipairs(track.turns) do
    if turn.remaining<q.remaining-0.2 then
      stop=math.max(stop,turn.remaining)
      break
    end
  end
  local j=i+1
  while j<#path and path[j].remaining>stop do j=j+1 end
  local function check(t)
    local len=walk.distance(p,t)
    -- A checked stair landing may be farther than the usual six-yalm drift radius.
    return len>0.04 and len<=8 and walk.reaches(p,t)
  end
  local a,b=path[j-1],path[j]
  local t=sample(a,b,(a.remaining-stop)/math.max(0.0001,a.remaining-b.remaining))
  -- Interpolated points must still lie on the right floor. If a proposed chord is
  -- blocked, keep the original bend rather than smoothing across the obstacle.
  if t~=a and t~=b then
    local y=game.floor(t.x,t.z,t.y)
    if y and math.abs(y-t.y)<1.25 then t.y=y else t=nil end
  end
  if t and t.remaining<=q.remaining and check(t) and (t==b or walk.reaches(t,b)) then
    return t,t==b and j or j-1
  end
  for k=j-1,i+1,-1 do
    if path[k].remaining<=q.remaining and check(path[k]) then return path[k],k end
  end
  if check(q) and (q==path[i+1] or walk.reaches(q,path[i+1])) then
    return q,q==path[i+1] and i+1 or i
  end
  if check(path[i+1]) then return path[i+1],i+1 end
end

-- Follow the same polyline as the ribbon. Limit lookahead at a real junction and
-- fall back to its first checked edge if averaging would cut through terrain.
local function bearing(p,trail,turn,offset)
  local a,budget=p,math.min(7,9-offset/2)
  for _,q in ipairs(trail) do
    local d=walk.distance(a,q)
    if d>=budget and d>0 then
      local f=budget/d
      a={x=a.x+f*(q.x-a.x),y=a.y+f*(q.y-a.y),z=a.z+f*(q.z-a.z)}
      break
    end
    budget=budget-d
    a=q
    if turn and q.remaining<=turn.remaining then break end
  end
  local len=walk.distance(p,a)
  local first=trail[1]
  if len<0.2 or (first.x-p.x)*(a.x-p.x)+(first.z-p.z)*(a.z-p.z)<=0 then return first end
  local f=math.min(1,5.5/len)
  local goal={x=p.x+f*(a.x-p.x),z=p.z+f*(a.z-p.z),y=p.y+f*(a.y-p.y)}
  goal.y=game.floor(goal.x,goal.z,goal.y) or goal.y
  if walk.reaches(p,goal) then return goal end
  return first
end

local function guidance(track,p,zones,node,k,d,trail)
  local path=track.path
  local view={zones=zones,path=path,first=k,turns=track.turns,entry=node,
              distance=walk.distance(p,node)+node.remaining,trail=trail or {node}}
  for _,turn in ipairs(track.turns) do
    if turn.remaining<=node.remaining then view.next_turn=turn break end
  end
  for j=k+1,math.min(k+15,#path) do
    view.trail[#view.trail+1]=path[j]
    if node.remaining-path[j].remaining>=28 then break end
  end
  view.point=bearing(p,view.trail,view.next_turn,d)
  view.heading={x=view.point.x-p.x,z=view.point.z-p.z}
  return view
end

-- Only collect targets when the player actually leaves the route. Give the worker
-- several landing points so a tree in front of the closest one need not force a U-turn.
local function targets(self,p)
  local path,choices=self.path,{}
  local function add(q,i)
    if not self.progress or q.remaining<=self.progress+0.001 then
      choices[#choices+1]={at=q,index=i,d=walk.distance(p,q)}
    end
  end
  for i=self.index,#path-1 do
    local a,b=path[i],path[i+1]
    add(a,i)
    local q=projection(p,a,b,self.progress)
    if q~=a and q~=b then add(q,i) end
  end
  add(path[#path],#path)
  table.sort(choices,function(a,b)
    if a.d==b.d then return a.index<b.index end
    return a.d<b.d
  end)
  local goals={}
  for i=1,math.min(#choices,64) do
    local q=choices[i].at
    goals[i]={x=q.x,y=q.y,z=q.z,tolerance=0.35}
  end
  return goals,choices
end

-- Pull the return taut across the join, using the same short walking sweeps
-- as the zone smoother. The original leg and all its distances remain intact.
local function chord(start,goal)
  local distance=walk.distance(start,goal)
  if distance<0.1 or distance>24 then return end
  local count=math.ceil(distance/3.75)
  start={x=start.x,y=start.y,z=start.z,remaining=distance+goal.remaining}
  local a=start
  local points={}
  for n=1,count do
    local b=sample(start,goal,n/count)
    if n<count then b.y=game.floor(b.x,b.z,a.y) end
    if not b.y or not walk.reaches(a,b) then return end
    points[n]={x=a.x,y=a.y,z=a.z,remaining=distance*(count+1-n)/count}
    a=b
  end
  points[count+1]=goal
  return points
end

local function follow(track,p,zones,q,i,d)
  local node,k=entry(track,p,q,i,d)
  if not node then return end
  -- Only actual progress can retire a segment, never a lookahead or a repair target.
  track.progress,track.index=q.remaining,i
  -- When the next bend doubles back, test a diagonal to the returning
  -- arm before telling the player to walk away from it. Limit both lookahead
  -- and sweeps. The original path stays intact if a wall separates the arms.
  local path=track.path
  local a,b=path[i],path[i+1]
  local far=i
  while far<#path and q.remaining-path[far+1].remaining<=32 do far=far+1 end
  local attempts=0
  for j=far,k+1,-1 do
    local target,prev=path[j],path[j-1]
    local saving=q.remaining-target.remaining-walk.distance(p,target)
    if saving>4 and (b.x-a.x)*(target.x-prev.x)+(b.z-a.z)*(target.z-prev.z)<0 then
      local direct=chord(p,target)
      if direct then
        table.remove(direct,1)
        return guidance(track,p,zones,target,j,d,direct)
      end
      attempts=attempts+1
      if attempts==2 then break end
    end
  end
  return guidance(track,p,zones,node,k,d)
end

local function joined(path,bridge,anchor,index)
  local points={}
  for j=1,#bridge-1 do
    local n=bridge[j]
    points[j]={x=n.x,y=n.y,z=n.z,remaining=n.remaining+anchor.remaining}
  end
  points[#points+1]=anchor
  for j=index+1,#path do points[#points+1]=path[j] end
  return {path=points,index=1,turns=routes.turns(points)}
end

-- The shortest way to touch the line can lead straight back the way we came.
-- Compare the combined distance, including the walk after landing on the line.
local function connect(self,bridge,choices)
  local last=bridge and bridge[#bridge]
  if not last then return end
  for i=1,math.min(#choices,64) do
    local target=choices[i]
    local anchor,index=target.at,target.index
    if walk.distance(anchor,last)<0.15 and math.abs(anchor.y-last.y)<0.5 then
      local cut=1
      while cut<#bridge and bridge[cut].remaining>16 do cut=cut+1 end
      local start,path=bridge[cut],self.path
      local cost=start.remaining+anchor.remaining
      local ahead=math.min(16,math.max(6,start.remaining))
      local far=index
      while far<#path and anchor.remaining-path[far+1].remaining<=ahead do far=far+1 end
      for j=far,math.max(index+1,far-3),-1 do
        local goal=path[j]
        if walk.distance(start,goal)+goal.remaining<cost-0.5 then
          local shortcut=chord(start,goal)
          if shortcut then
            local prefix={}
            for k=1,cut-1 do
              local p=bridge[k]
              prefix[k]={x=p.x,y=p.y,z=p.z,remaining=p.remaining-start.remaining+shortcut[1].remaining}
            end
            for _,n in ipairs(shortcut) do prefix[#prefix+1]=n end
            local detour=joined(path,prefix,goal,j)
            detour.landing=j
            return detour
          end
        end
      end
      return joined(path,bridge,anchor,index)
    end
  end
end

local function rejoin(self,p)
  if self.repair then
    local done,bridge=self.search()
    if not done then return end
    self.detour=connect(self,bridge,self.repair)
    self.search,self.repair=nil,nil
    if not self.detour then
      self.retry_join=os.clock()+2
      return
    end
    self.retry_join=nil
  end
  if self.detour then
    local q,i,d=nearest(self.detour,p)
    if d<=3 then
      local view=follow(self.detour,p,self.zones,q,i,d)
      if view then return view end
    end
    self.detour=nil
  end
  if self.retry_join and os.clock()<self.retry_join and walk.distance(p,self.departure)<1.5 then return end
  local goals,choices=targets(self,p)
  self.departure={x=p.x,y=p.y,z=p.z}
  self.repair,self.retry_join=choices,nil
  self.search=walk.search(self.departure,goals,true)
end

function Guide:changed_stop(me)
  return self.zone==me.zone and self.stop and transit.stop(me,self.pin,self.ride)~=self.stop
end

function Guide:update(me)
  local p=me.pos
  local move_threshold=(self.fail_count or 0)>0 and 16 or 4
  if self.zone~=me.zone or self:changed_stop(me) or (self.retry and (os.clock()>=self.retry or walk.distance(p,self.start)>move_threshold)) then
    if self.zone~=me.zone or self:changed_stop(me) then self.fail_count=0 end
    self.blocked={}
    self:plan(me)
  end
  local view={zones=self.zones,status=self.status}
  if self.stop and self.status==transit.prompt(self.stop) then view.at_stop=true end
  if self.search and not self.repair then
    local done,path=self.search()
    if not done then return view end
    self.search=nil
    if not path or #path==0 then
      if self.stop then
        -- A local search failure only concerns the approach. The next zone
        -- is reached by transport and must not be blacklisted as a walking exit.
        local stop=(self.stop.prompt or self.stop.label=="Airship") and "airship gate"
          or self.stop.label=="Ferry" and "ferry dock" or "Home Point"
        self.status,self.retry="No path to "..stop,os.clock()+8
        return {zones=self.zones,status=self.status}
      end
      if self.zones[2] then
        -- Local collision or a closed gate does not invalidate the zone
        -- connection. Never substitute a longer trip for a failed approach.
        local next_zone=self.zones[2]
        self.blocked[next_zone]=true
        local alternative=routes.zones(me.zone,self.pin.zone,game.zone_lines(),self.blocked)
        if not self.zones.rides and alternative and #alternative<=#self.zones then
          self:plan(me)
        else
          self.blocked[next_zone]=nil
          self.status,self.retry="Retrying exit approach",os.clock()+6
        end
        return {zones=self.zones,status=self.status}
      end
      self.fail_count=(self.fail_count or 0)+1
      local backoff=math.min(60,8*(2^math.min(self.fail_count-1,3)))
      self.status,self.retry="No walkable path found",os.clock()+backoff
      return {zones=self.zones,status=self.status}
    end
    self.fail_count=0
    self.path=path
    self.turns=routes.turns(path)
    self.status=nil
  end
  if not self.path then return view end
  local finish=self.path[#self.path]
  if self.stop and transit.at_stop(p,self.stop) then
    view.status,view.at_stop=transit.prompt(self.stop),true
    return view
  end
  if walk.distance(p,finish)<1.1 and math.abs(p.y-finish.y)<1.5 and walk.reaches(p,finish) then
    if self.zones[2] then view.status="Cross the exit"
    elseif self.pin.map and (game.map() or {}).number~=self.pin.map then view.status="Different map page"
    else view.status="Arrived" end
    return view
  end
  local q,i,d=nearest(self,p)
  local landing=self.detour and self.detour.landing
  if landing and d>1.5 and d<=6 and q.remaining>self.path[landing].remaining then
    -- Keep the checked landing instead of snapping sideways at the sweep limit.
    local target=self.path[landing]
    local direct=chord(p,target)
    if direct then
      table.remove(direct,1)
      return guidance(self,p,self.zones,target,landing,0,direct)
    end
  end
  if d<=6 then
    local direct=follow(self,p,self.zones,q,i,d)
    if direct then
      if self.repair and nav and nav.cancel then nav.cancel() end
      self.repair,self.search,self.detour,self.retry_join=nil,nil,nil,nil
      return direct
    end
  end
  -- Keep the known route visible on the map while there is no checked connection to it.
  return rejoin(self,p) or {zones=self.zones,leg=self.path,first=self.index,
      status=self.retry_join and "No safe return found" or "Rejoining route"}
end

return Guide
