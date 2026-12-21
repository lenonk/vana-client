## Event op 0xb6 sets the range slot too (2026-12-20)

- Op 0xb6 (FUN_100b1240, 30261204_0; case 0xb6 of the event VM FUN_100bc370) subs 2..0xa write the event actor's look
  word for slot `sub - 2` (face head body hands legs feet main sub range) at +0xfc + 2 x slot, so sub 0xa writes the
  range at +0x10c, and mark the slot in the u16 at +0xf4 (bit 8 for the range). Sub 0x16 writes the player's race and
  all nine slots, the range from val@0x14. Sub 0xb writes the race and slots 0..7 (+0xfc..+0x10a), not the range.
- The model loader FUN_100d3050 (30261204_0) loads all nine slots. It replaces each word's top four bits with the
  slot's own number and reads the model id from the low 12 bits, so a range word of 0 sent without its slot bits is
  range model 0. Its race tables (pointer per race at 0x10360378) match `SLOT_RANGES`: a Hume's range 0 is file 9416
  (a `wep2` placeholder), range 67 is file 9483 (a `wep2` mesh with its texture).
- Scheduler op 0x75 (in FUN_100580b0, 30261204_0: show FUN_100d6000, hide FUN_100d61d0) only shows or hides the
  meshes named `wep` + N in the actor's loaded parts. For N = 0 / 1 it also starts or stops the weapon glow
  (FUN_100d60d0 / FUN_100d6270); for N = 2 it loads nothing. So a scene that plays an instrument gives the actor its
  range model first.
- Seen in the event data: in zone 244 events 0x27a7 / 0x27e3 the piper (actor 0x10f40c5) has a thread at 0x0080
  that runs op 0xb6 sub 0xa with 67. The main event starts it (0x3bdb, 0x3e86; at 0x560d it runs it and waits,
  op 0x29) just before the piper's `fue0` (file 50134), whose op 0x75 shows `wep2`. Zone 82 event 107 does the same for npc399 (thread at 0x0096,
  started at 0x14ae, `fue0` at 0x14b8). The 0x00E the game sends for the piper has range 0.
- Ours: `client/event.rs` `event_look` had no range slot, so sub 0xa left the range as it was. The piper's model
  was still made again (his 0x00E look became an event look with the same parts), with range 0's placeholder
  `wep2`, so he played with empty hands. Sub 0x16 kept the player's old range. Op 0xb6 sub 0xa is in 183 places
  across 23 zones' event scripts, sub 0x16 in 12 across zones 210, 232, 236 and 239 (`event-dump` of every zone).
- Seen in game: the piper holds his pipe in Upper Jeuno event 10151 (from Laila's "That pipe...?") and in
  Jugner Forest [S] event 107. The slot setter has a unit test.
