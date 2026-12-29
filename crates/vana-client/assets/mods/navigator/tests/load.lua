-- Register with the real host and render the field controls without a live character.
load(TEST.source("init.lua"), "@init.lua")()
local panel = require("panel")
local screen = {width=2340,height=1080,ui_scale=2.08}
local p = {zone=100,pos={x=0,y=0,z=0}}
local function idle() end
res.zone=function() return "West Ronfaure" end
local app={open=idle,picker=idle}
panel.show(p,screen,2.7,nil,app,false)
game.map = function()
  return {zone=100,number=1,kind="map",owned=true,px_per_unit=2,origin={x=-256,y=-256}}
end
panel.show(p,screen,2.7,{tab="map"},app,false)
p.heading=math.pi/2
panel.update_location(p)
game.floor=function() return 0 end
game.camera = function() return {eye={x=0,z=-5},look={x=0,z=0}} end
draw.to_screen = function() return {x=1170,y=420,on_screen=true} end
require("pointer").show(p,{zone=102},{point={x=4,z=0},zones={100,102},distance=20},tostring,screen,2.7)
