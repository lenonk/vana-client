-- Incremental weighted A*. Only the loaded zone has collision. Vana exposes floor samples and
-- segment casts to mods, not the client's full player sweep. Never substitute a direct bearing
-- for a missing path.
local M = {}
local STEP, LIMIT = 2, 18000
local dirs = { {1,0}, {-1,0}, {0,1}, {0,-1}, {1,1}, {1,-1}, {-1,1}, {-1,-1} }

function M.distance(a, b)
  return math.sqrt((a.x - b.x)^2 + (a.z - b.z)^2)
end

-- Check the footing between grid points, then the centre and shoulders. Entity y increases down.
local function trace(a, x, z)
  local dx, dz = x - a.x, z - a.z
  local len = math.sqrt(dx*dx + dz*dz)
  if len < 0.001 then return a.y end
  local count, y = math.ceil(len / 0.85), a.y
  for i = 1, count do
    local h = game.floor(a.x + dx*i/count, a.z + dz*i/count, y)
    if not h or math.abs(y - h) > 1 then return end
    y = h
  end
  for i = -1, 1 do
    local ox, oz = -dz * 0.32 * i / len, dx * 0.32 * i / len
    if game.raycast({x=a.x+ox, y=a.y-0.7, z=a.z+oz}, {x=x+ox, y=y-0.7, z=z+oz}) then return end
  end
  return y
end

function M.reaches(a, b)
  if nav and nav.reaches and b.y then return nav.reaches(a,b) end
  local y = trace(a, b.x, b.z)
  return y and (not b.y or math.abs(y - b.y) <= (b.tolerance or 1.25))
end

local function push(heap, n)
  local i = #heap + 1
  while i > 1 do
    local p = i // 2
    if heap[p].f <= n.f then break end
    heap[i], i = heap[p], p
  end
  heap[i] = n
end

local function pop(heap)
  local first, last, i = heap[1], table.remove(heap), 1
  if #heap == 0 then return first end
  while i*2 <= #heap do
    local j = i*2
    if heap[j+1] and heap[j+1].f < heap[j].f then j = j+1 end
    if heap[j].f >= last.f then break end
    heap[i], i = heap[j], j
  end
  heap[i] = last
  return first
end

local function path(node)
  local reverse, result, distance = {}, {}, 0
  while node do
    reverse[#reverse+1] = { x=node.x, y=node.y, z=node.z, remaining=distance }
    if node.prev then distance = distance + M.distance(node, node.prev) end
    node = node.prev
  end
  for i = #reverse, 1, -1 do result[#result+1] = reverse[i] end
  return result
end

-- Start on the actual player position, with separate cells for vertically stacked floors.
function M.search(start, goals, rejoin)
  if nav and nav.step then
    return function()
      local done, path = nav.step(start,goals,rejoin)
      start, goals = nil, nil
      return done, path
    end
  end
  local deadline
  local function search()
    local best, heap, count = {}, {}, 0
    local finish,cost=nil,math.huge
    local function visit(i, j, y, g, prev)
      local key = i .. ":" .. j .. ":" .. math.floor(y/2 + 0.5)
      if best[key] and best[key] <= g then return end
      local n = { i=i, j=j, x=start.x+i*STEP, y=y, z=start.z+j*STEP, prev=prev, key=key, g=g }
      local h = math.huge
      for _, b in ipairs(goals) do h = math.min(h, M.distance(n, b)) end
      n.f = g + (rejoin and 1 or 1.18)*h
      best[key] = g
      count = count + 1
      push(heap, n)
    end
    visit(0, 0, start.y, 0)
    while #heap > 0 and count < LIMIT do
      local a = pop(heap)
      if a.f>=cost then break end
      if best[a.key] == a.g then
        for _, b in ipairs(goals) do
          local gap=M.distance(a,b)
          if gap<=STEP*1.5 and a.g+gap<cost then
            local y = trace(a, b.x, b.z)
            if y and (not b.y or math.abs(y - b.y) <= (b.tolerance or 1.25)) then
              finish,cost={ x=b.x, z=b.z, y=y, prev=a },a.g+gap
              if not rejoin then return path(finish) end
            end
          end
        end
        for _, d in ipairs(dirs) do
          if os.clock() >= deadline then coroutine.yield() end
          local i, j = a.i + d[1], a.j + d[2]
          local y = trace(a, start.x+i*STEP, start.z+j*STEP)
          if y then visit(i, j, y, a.g + (d[1]*d[2] == 0 and STEP or STEP*math.sqrt(2)), a) end
        end
      end
    end
    if finish then return path(finish) end
  end
  local thread = coroutine.create(search)
  return function()
    deadline = os.clock() + 0.001
    local ok, result = coroutine.resume(thread)
    if not ok then error(result) end
    return coroutine.status(thread) == "dead", result
  end
end

return M
