local routes = require("routes")
-- Port San d'Oria to La Theine Plateau by the exits in Vana's zone table.
local path = routes.zones(232, 102, { { name = "z6g0xxxx" } })
assert(table.concat(path, ",") == "232,231,100,102")
assert(not routes.zones(232, 102, {})) -- an exit missing in the live zone cannot be used
assert(not routes.zones(232, 999, { { name = "z6g0xxxx" } }))
assert(routes.zones(102, 102, {})[1] == 102)
