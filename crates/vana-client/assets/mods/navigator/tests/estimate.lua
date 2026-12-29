local estimate=require("estimate")
local function preview(zones,distance,mode,pin)
  local view={zones=zones,distance=distance,path={{x=-65,z=-741}}}
  pin=pin or {}
  pin.travel=mode
  return estimate.remaining(view,pin,5,10)
end
local foot=preview({117},300,"walk")
assert(foot.seconds==60 and foot.yalms==300)
local mounted=preview({117},300,"chocobo")
assert(mounted.seconds==30 and mounted.yalms==300)
local town=preview({241},300,"chocobo")
assert(town.seconds==60 and not town.mounted,"no Chocobo speed inside Windurst Woods")
local trip=preview({117,116,241},300,"chocobo",{x=124,z=60})
assert(trip.yalms>1650 and trip.yalms<1670,"include East Sarutabaruta and the final pin")
assert(trip.seconds==math.ceil((trip.yalms-100)/10+100/5),"walk the last 100 yalms through town")
assert(estimate.time(61)=="1m 01s" and estimate.time(3900)=="1h 05m")
local ship=preview({246,240,241,stop={label="Airship dock"}},50,"ship")
assert(ship.seconds==10 and ship.yalms==50 and ship.scope=="to stop","exclude unknown departure and wait")
local missing=preview({117,999,241},30,"walk")
assert(missing.scope=="this zone" and missing.yalms==30)
assert(not estimate.remaining({status="In transit"}, {},5,10))
local bound=estimate.remaining({zones={117},distance=30}, {},0,0)
assert(bound.yalms==30 and bound.seconds==nil,"no fabricated ETA when rooted")
