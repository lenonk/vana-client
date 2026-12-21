## Event op 0x55 waits for the scheduler's effect task (2026-12-19)

- Op 0x45 (FUN_100b45b0 -> FUN_100b4480 -> FUN_10062f10 -> FUN_10056d70, 30261204_0) makes the scheduler's task in
  the effect task list at once when FUN_10072380 finds the scheduler, after FUN_100732a0 asks for the file.
  FUN_100732a0 reads a file that is not in yet before it returns (FUN_101c5e00 into a buffer, which FUN_10073520
  parses and which is freed before the return), so the retail client makes the task on the op's frame. Ours queues
  the start until the file is in, then runs it.
- Op 0x55 (FUN_100b4a40 -> FUN_100b4be0 -> FUN_10062fc0) reports busy while the scheduler's file is listed but not
  ready (FUN_10073e70, FUN_10071150), or while FUN_10057110 finds a task of that scheduler on the (actor, target)
  pair. So the wait lasts until the task's ops have run, including a scheduler with no waits of its own.
- Op 0x52 (FUN_100b49c0 -> FUN_100b4ac0 -> FUN_10062f70 -> FUN_10056ff0) stops the task.
- Ops 0x45, 0x52 and 0x55 act only when both actors have their model object (+0x120 bit 9), and op 0x55 asks again
  at each poll. FUN_1008f830 sets the bit as it makes the model (+0xa0), before the model's files are in, and clears
  it when the model object can't be made; FUN_100929f0 clears it as it frees the model. So a scheduler on an actor
  with no model neither starts nor holds the event, and a model freed during the wait ends it. `LiveHost::modelled`,
  which the op 0x45 and op 0x55 families ask (0x45, 0x62, 0x9f, 0xbb, 0xc5, 0xcd, 0xd0, 0xd5; 0x55, 0xa0, 0xa2,
  0xbc, 0xc6, 0xce, 0xd1, 0xd6), and ops 0x2c, 0x2d, 0x51, 0x6c, 0x76 and 0x99, used to ask only that the actor
  exists. It now asks for a character model loaded or on its way (a look queued for the loader, as an event's op
  0xb6 queues one, or its key loading), not freed for an unload mark since; ships count once loaded, and doors and
  lifts (no model to wait for; not checked against the retail client's door actors). A failed load counts as no
  model: ours, not retail's, which keeps the bit when only the files are bad. Without that, op 0x55 could wait for
  ever: an effects task's motion op on an actor with no model retries every frame, and effects tasks have no time
  limit.
- Ours: an event scheduler has two halves, the camera runner's copy and the effects task, which starts at the next
  effects tick. The wait used to ask only the runner's copy, which ends at once for a scheduler with no waits.
  The op 0x52 after the wait then dropped the effects task before its ops ran. In zone 230 event 0x3a7 (DAT 57080),
  `sa15` turns the screen blur on (screen op 0x0e) and `0000`'s op 0x0e with alpha 0 turns it off. The off op was
  dropped, so the blur stayed on over the whole world after the scene. The wait now counts both halves.
- The task's speed (FUN_10056de0 -> FUN_10057370 -> FUN_100574e0, +0x9c) comes from op 0x45's last operand: 0
  gives 1.0, 1 sets the loop flag +0x141 with speed 1.0, and n > 1 gives n / the scheduler's length (resource
  +0x7c). Our effects task now takes the camera runner's speed for n > 1, so a wait on a sped-up scheduler ends
  with the runner's copy. Six schedulers that events wait on are started that way, e.g. DAT 30866's `s083` (120
  ticks, n = 60). The loop flag is not carried to the effects task: no event in the sweep waits on a scheduler
  started with 1.
- Besides screen op 0x0e, the retail client turns the blur off in the area unload FUN_1018cce0. Its callers are
  the zone and area load FUN_1018cbc0, event op 0x34 (FUN_100b5b80, on one branch; op 0x35's FUN_100b5c60 does not
  call it), FUN_1018ca00, FUN_1023ae30 and FUN_102472e0.
- Checked by tests that load DAT 57080 and run `0000` to its end, and run DAT 30866's `s083` at speeds 1 and 0.5.
  Checked across the game data with a one-off audit: an event sweep of every zone listed the 5418 schedulers that
  ops 0x55, 0xa0, 0xa2, 0xbc, 0xc6, 0xce, 0xd1 and 0xd6 wait on. Each was run in the effects engine with no actors:
  5402 ended 3 to 5 ticks after the runner's length, and the other 16 are not in their files (the entry is dropped
  after 1 tick). `sched_wait_ends_with_the_model` runs ops 0x45 and 0x55 on a task that
  never ends: op 0x55 holds while the model is there and lets the event go on once it is gone. Not covered: ops
  that wait on a real actor, which the audit ran without, and `LiveHost::modelled` itself (no test makes a World). Seen in game: zone 230
  event 0x3a7 on a local LandSandBoat server, where the screen goes hazy at Lilisette's "Oh..." and is clear again
  by Amaura's next line.
