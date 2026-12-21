## Scheduler op 0xba holds a counted motion's last pose (2026-12-21)
<!-- dll-build: 30261204_0 -->

- Scheduler op 0xba (FUN_100580b0 case 0xba) on a CXiSkeletonActor calls FUN_100d5520(u32 @8 != 0), which sets or
  clears drawobj +0x840 bit 23.
- FUN_100c84b0, the status motion's re-pick (called only from the actor update FUN_100c64c0), returns at once with
  +0x80 set. When the name is the same and no counted motion has ended (vtable +0x200), it only updates the rate.
  Otherwise, with +0x840 bit 23 set it returns before FUN_100cda10 queues anything. So with the bit up the last
  pose of a counted motion stays: the status motion is not queued again at its end.
- Scheduler op 0x28 (FUN_100580b0 case 0x28) calls FUN_100cda10 itself and so queues the status motion past the
  bit.
- FUN_100d5520(0) clears it in:
  - the event ops 0x6b and 0x5e (FUN_100b7160 / FUN_100b72d0), with the idle name (+0x7c8) and +0x7d8 blanked;
  - FUN_100bd6e0, reached from the unbind FUN_1008ef20 (+0x120 bits 7 / 8 off) and from FUN_1008eeb0;
  - the event's end FUN_100ae4e0, which calls FUN_1008ef20 on each bound actor (+0x120 bit 7) and, inside the
    same block, clears it again where it puts the idle back (+0x120 bit 9, status not 3..5);
  - the drawobj's init FUN_100c5e50.
  No other caller of FUN_100d5520 was found (xrefs in 30261204_0).
- FUN_1008eeb0, from the event's bind step FUN_100aef90, reaches FUN_100bd6e0 only when the actor did not become
  bound (+0x120 bit 7 still clear after FUN_100bd290); it is not a clear of a bound actor's lock.
- The drawobj's init FUN_100c5e50 runs from each skeleton actor constructor (FUN_100c5390, FUN_100c5650,
  FUN_100c57d0, FUN_100c5970, FUN_100c5aa0) and from FUN_100d7330, so a new model starts with the lock off.
- Ours: `lock_holds` (client/mod.rs) keeps the re-pick off while `Actor::motion_lock` is set, except for the stance
  op and an empty queue. `event::unlock` clears it for ops 0x5e / 0x6b, `event::unbind` and the event's end, and
  drops a lock the effects queued that frame (`motion_locks` are applied after the event's update; retail writes
  the bit as the op runs). A new model clears it where ours makes one (`actor.key` changes). Before, the lock only
  kept the status switch of `actmotion` from running, and a counted motion's end queued the idle anyway.
- The lock is set only by scheduler op 0xba: a scan of the game's DATs (2026-12-21) found 655 schedulers with op
  0xba 1, each also playing a motion (op 0x05), and 9 with op 0xba 0. Their files were not each tied to an event.
- *(Ours, on purpose not retail's.)* An actor with nothing queued in regions 0..4 still takes its stand-in under
  the lock.
- Where it shows: zone 293 (Reisenjima Sanctorium) event 0xb, Tenzen (0x11250b0). His one-shots `tob0`, `atk0`,
  `run1`, `mir0` and `car4` (motion files 70272..70275) each set op 0xba 1 right after their op 0x05. Ours stood
  him up in the idle between them until the next kneel. And event 0xc, Iroha's `tae4` (file 70260): her fighting
  stance and weapon gave way to the idle two seconds before the scene's end.
- Seen in game (2026-12-21, both scenes on a local server, built over the event-idle-blank change): Tenzen holds
  each pose until the next motion, and Iroha keeps her stance and weapon until the fade-out.
