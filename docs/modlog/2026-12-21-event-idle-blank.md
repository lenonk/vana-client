## Event ops 0x5e / 0x6b queue the new idle at once (2026-12-21)
<!-- dll-build: 30261204_0 -->

- Op 0x6b (FUN_100b7160) takes its actor from the script. Op 0x5e (FUN_100b72d0) uses the thread's own actor.
  Both act only on an actor with +0x120 bit 9 set, in this order:
  - stop the scheduler the last motion op started on it (FUN_10087e30);
  - write the 4cc to +0x1a4;
  - on a CXiSkeletonActor, write it to +0x7c8 as well;
  - blank +0x7d8 (0x20202020);
  - clear the op 0xba bit (FUN_100d5520(0)).
- +0x7d8 is the name of the status motion last queued. With it blank, the next re-pick (FUN_100c84b0) sees a name
  change and queues the idle (FUN_100cda10), even over a looping scheduler motion.
- The op 0xba lock's half of these ops is in MODLOG "Scheduler op 0xba holds a counted motion's last pose": this
  change is the +0x7d8 blank alone.
- Ours had set the event idle and cut the planned play, but kept the queued status name. When that name was
  already the new idle (the player's `idl0`), nothing was queued and the looping motion played on. Ours now blanks
  it there (`Actor::status_blank`).
- Where it shows: zone 293 (Reisenjima Sanctorium) event 0xc. The player's thread plays the wind loop `wnd0`
  (motion `pfi`), and the script ends it at 0x38e1 with op 0x6b `idl0` on the player. Ours kept the player
  blown by the wind while Iroha stood up (`tae1`).
- Seen in game (2026-12-21, the scene on a local server, built over the event-motion-lock change): the player
  stops being blown before Iroha stands.
