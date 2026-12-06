## Zone-in: an event's area gives way to the zone (2026-12-04)

An event that swaps the scene (ops 0x34 / 0x35) and ends, or is released, before its script swaps it back leaves
its area up. A zone-in into the same zone then kept it: the zone-in skips the load when the zone and scene are the
ones already loaded, and that test did not look at the event's area. Seen in Eastern Adoulin (zone 257) with event
0x5dc released in its castle hall scene (area 584): after a zone-in into 257 the hall was still drawn where the
town should be.

- Retail loads the area at every zone-in. The zone-in setup FUN_10094190 calls FUN_1018c970 with a map number
  the 0x00A gave: the u16 @0x42 (kept at +0x40e2c by the 0x00A's handler FUN_100faf90) when FUN_100fc2b0() has
  bit 0x100 clear, else the u16 @0xAA (+0x40e30). FUN_1018cad0 under it frees the loaded area (FUN_1018cbf0) and
  loads the file (FUN_1018cc70(FUN_1017a3c0(id))) with no test for the id already loaded. Read in 30261102_0.
- FUN_1018c970 has eight direct callers in that build: the event ops 0x34 / 0x35 (FUN_100b5a90 / FUN_100b5b70),
  the zone-in setup (its two calls), FUN_1023ad30 (two calls with fixed areas 0x2e8 and 0x84; the character
  screens' function, not a zone-in), the effect scheduler (FUN_10057fb0 case 0x7b) and FUN_102442e0 (fixed
  area 0x2e8). The event's end (FUN_100ae960, FUN_100ae3f0) is not among them, and the functions those two call
  directly load no area: after a release (s2c 0x052 mode 2, FUN_100a2050 case 2, taken in FUN_10096640) only a
  registered end handler (op 0x7a sub 4) or the next zone-in brings the zone back. Event 0x5dc registers none.
- Ours: skipping the load for the zone and scene already loaded stays, and is ours, not retail's. It is no longer
  taken while an event's area is shown, asked for or loading (`AreaSwitch::active`); the zone then loads as at any
  other zone-in, which resets the area state. Test `event_area_ends_the_same_zone_shortcut`.
- Open, not answerable from the client's code: what the server sends in retail play after it skips an event. A capture of a
  skipped cutscene would show whether a zone-in follows.
- Not seen in game yet.
