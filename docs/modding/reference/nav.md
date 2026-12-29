# `nav`

Terrain route search, ground reachability checks, and travel speed queries on the active zone ground.

## Functions

| Function | What it does |
| --- | --- |
| [`nav.travel_speeds()`](#navtravel_speeds) | Current walking and mounted (chocobo) speeds in world units per second. |
| [`nav.cancel()`](#navcancel) | Cancels any in-progress background route search. |
| [`nav.step(start?, goals?, rejoin?)`](#navstep) | Starts or polls the background terrain route search to one or more goal tables. |
| [`nav.sub_area()`](#navsub_area) | Current sub-area id in the active zone scene, if any. |
| [`nav.reaches(a, b)`](#navreaches) | Whether a straight walking check between two `{x, y, z}` points succeeds on the zone ground. |

## `nav.travel_speeds`

```lua
nav.travel_speeds() -> number, number
```

Current walking and mounted (chocobo) speeds in world units per second.

**Returns** `number, number` — walking speed and mounted speed.

## `nav.cancel`

```lua
nav.cancel() -> nil
```

Cancels any in-progress background route search.

Returns nothing.

## `nav.step`

```lua
nav.step(start?, goals?, rejoin?) -> boolean, table?
```

Starts or polls the background terrain route search to one or more goal tables.

**Parameters**

| Name | Type | Default | What it is |
| --- | --- | --- | --- |
| `start` | `table?` | `nil` | Starting position `{x, y, z}`. |
| `goals` | `table?` | `nil` | Array of `{x, y, z, tolerance?}` goal tables (`tolerance` defaults to `1.25` yalms). |
| `rejoin` | `boolean?` | `false` | Start a new search that looks for the shortest way back to any of the goals. |

**Returns** `boolean, table?` — whether the search is done, and an array of `{x, y, z, remaining}` points if a path was found (`remaining` is horizontal distance along the path to the goal).

## `nav.sub_area`

```lua
nav.sub_area() -> integer?
```

Current sub-area id in the active zone scene, if any.

**Returns** `integer?` — the sub-area id, or `nil`.

## `nav.reaches`

```lua
nav.reaches(a, b) -> boolean
```

Whether a straight walking check between two `{x, y, z}` points succeeds on the zone ground.

**Parameters**

| Name | Type | Default | What it is |
| --- | --- | --- | --- |
| `a` | `table` | required | First `{x, y, z}` point. |
| `b` | `table` | required | Second `{x, y, z}` point. |

**Returns** `boolean` — `true` if `b` is reachable from `a` in a straight walk.
