-- World coordinates, with negative Y up. Both the arrow and trail use Vana's depth test.
local M = {}
local panel = require("panel")
local function face(id, a,b,c,colour)
  draw.tri(id,{a=a,b=b,c=c,colour=colour})
end

-- Closed prism with a raised ridge. World triangles test against the scene but don't
-- write depth. Submit back faces first and sort visible faces from far to near.
local function arrow(p,goal)
  local dx,dz=goal.x-p.x,goal.z-p.z
  local len=math.sqrt(dx*dx+dz*dz)
  if len<0.001 then return end
  dx,dz=dx/len,dz/len
  local function v(f,r,h)
    return {x=p.x+dx*f-dz*r,y=p.y-2.65-h,z=p.z+dz*f+dx*r}
  end
  local top={v(1.06,0,0),v(-0.66,-0.64,0),v(-0.22,0,0.19),v(-0.66,0.64,0)}
  local low={v(1.06,0,-0.16),v(-0.66,-0.64,-0.16),v(-0.22,0,-0.16),v(-0.66,0.64,-0.16)}
  local eye=(game.camera and game.camera() or {}).eye or v(0,0,3)
  local triangles={}
  local function surface(a,b,c,colour)
    local x,y,z=b.x-a.x,b.y-a.y,b.z-a.z
    local i,j,k=c.x-a.x,c.y-a.y,c.z-a.z
    local ex,ey,ez=eye.x-a.x,(eye.y or p.y-5)-a.y,eye.z-a.z
    local facing=(y*k-z*j)*ex+(z*i-x*k)*ey+(x*j-y*i)*ez
    local d=(ex-(x+i)/3)^2+(ey-(y+j)/3)^2+(ez-(z+k)/3)^2
    triangles[#triangles+1]={a,b,c,colour,back=facing<=0,d=d}
  end
  surface(top[1],top[3],top[2],{255,242,177,255})
  surface(top[1],top[4],top[3],{255,179,41,255})
  surface(low[1],low[2],low[3],{137,68,13,255})
  surface(low[1],low[3],low[4],{107,46,12,255})
  local shades={{206,114,18,255},{156,76,14,255},{102,44,15,255},{179,85,10,255}}
  for i=1,4 do
    local j=i%4+1
    surface(top[i],top[j],low[j],shades[i])
    surface(top[i],low[j],low[i],shades[i])
  end
  table.sort(triangles,function(a,b)
    if a.back~=b.back then return a.back end
    return a.d>b.d
  end)
  for i,t in ipairs(triangles) do face("arrow"..i,t[1],t[2],t[3],t[4]) end
end

-- Adjacent strips share the same edge at each corner. Average only the edge normals,
-- never the checked centre line, so a smoothed bend cannot cut through a wall.
local function trail(p,nodes)
  local a={x=p.x,y=p.y-0.08,z=p.z}
  local left,right,n
  n=0
  for i,b in ipairs(nodes) do
    local dx,dz=b.x-a.x,b.z-a.z
    local len=math.sqrt(dx*dx+dz*dz)
    if len>0.01 then
      local sx,sz=a.x,a.z
      local steps=math.ceil(len/0.85)
      local nx,nz=-dz/len,dx/len
      local function edge(q,sign,x,z)
        return {x=q.x+sign*x*0.18,y=q.y,z=q.z+sign*z*0.18}
      end
      left=left or edge(a,-1,nx,nz)
      right=right or edge(a,1,nx,nz)
      for j=1,steps do
        local x,z=sx+dx*j/steps,sz+dz*j/steps
        local y=game.floor(x,z,a.y+0.08)
        if not y or math.abs(y-a.y)>1.25 then return end
        local nextp={x=x,y=y-0.08,z=z}
        local ox,oz=nx,nz
        local c=nodes[i+1]
        if c and j==steps then
          local ux,uz=c.x-b.x,c.z-b.z
          local d=math.sqrt(ux*ux+uz*uz)
          if d>0.01 then
            local dot=(dx*ux+dz*uz)/(len*d)
            local denom=math.max(0.8,1+dot)
            ox,oz=(nx-uz/d)/denom,(nz+ux/d)/denom
          end
        end
        local l,r=edge(nextp,-1,ox,oz),edge(nextp,1,ox,oz)
        local col={76,218,247,math.max(92,231-n*2)}
        face("trail"..(n+1),left,right,l,col)
        face("trail"..(n+2),right,r,l,col)
        n,a,left,right=n+2,nextp,l,r
      end
    end
  end
end

local last,last_mode,waiting
function M.clear()
  last,last_mode,waiting=nil,nil,nil
  draw.clear()
  hud.remove("zoneStrip")
  panel.clear_turn()
  for _,id in ipairs({"distanceCard","ahead","turnMarka1","turnMarka2","turnMarkb1","turnMarkb2",
      "turnMarkc1","turnMarkc2","turnMarkd1","turnMarkd2"}) do hud.remove(id) end
  hud.remove("distance")
  hud.remove("stops")
  hud.remove("maneuver")
  hud.remove("continueTo")
  hud.remove("turnStatus")
end

function M.show(me,pin,view,name,screen,u,mode)
  local p=me.pos
  -- The worker may take several frames. Keep the last checked ribbon in world space
  -- and the sampled bearing on the player until the replacement is ready.
  if view.leg and view.status=="Rejoining route" and last and last.path
      and last.zones==view.zones and last_mode==mode then
    waiting=waiting or os.clock()
    if os.clock()-waiting<0.75 then view=last end
  else
    waiting=nil
  end
  if view~=last or last_mode~=mode then
    draw.clear()
    last,last_mode=view,mode
    if mode~="arrow" and draw.tri and view.trail then trail(p,view.trail) end
  end
  -- Keep the sampled heading between updates. Walking past a short target must
  -- not flip the arrow backwards before the next guidance sample.
  if mode~="trail" and view.point and draw.tri then
    local h=view.heading
    arrow(p,h and {x=p.x+h.x,z=p.z+h.z} or view.point)
  end
  local at=draw.to_screen({x=p.x,y=p.y-2.65,z=p.z})
  local x,y=screen.width/2,screen.height*0.23
  if at and at.on_screen then
    x=math.max(160*u,math.min(screen.width-160*u,at.x))
    y=math.max(48*u,math.min(screen.height*0.65,at.y+22*u))
  end
  local next_zone=view.zones and view.zones[2]
  local ride=view.zones and view.zones.stop
  local label=ride and view.distance and ride.label or next_zone and name(next_zone) or pin.label or name(pin.zone)
  local line=view.distance and ("%d y"):format(math.ceil(view.distance)) or view.status
  local title=next_zone and name(view.zones[1]) or label
  panel.guidance(screen,u,view,mode,x,y,label,title.." · "..(line or "Finding path"),name)
end
return M
