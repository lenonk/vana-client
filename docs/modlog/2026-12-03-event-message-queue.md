## Event messages queue: lines said back to back are all shown (2026-12-03)

- User report: trading crystals to the Ephemeral Moogle (Mog Garden, zone 280, event 0x445) showed its two spoken
  lines and none of the "You have stored ..." lines retail shows after them. The script's loop prints one of
  messages 8808 / 8809 per element with op 0x48, with no op 0x23 between them, and ends the event (op 0x21) in the
  same tick.
- Ours kept one event message: a new one replaced the one still up, and a line reaches the log only when the HUD
  draws its page. So every such line but the last was replaced before it was drawn, and the last ended with its
  event.
- Retail (Ghidra, FFXiMain 30261102_0):
  - Op 0x1d is FUN_100b2100 and op 0x48 FUN_100b2200 (both set DAT_104893b8 = 1 and format the text with
    FUN_100964a0); they hand it to FUN_100ad5e0 / FUN_100ad660. Those make a 0x1304-byte message (FUN_100c2e20)
    when the list's +8 is set (FUN_100c3210), and FUN_100c3300 wraps it in a 100-byte entry (FUN_100c3060) that FUN_100c3260 puts
    at the tail of a list: head and tail at DAT_1048b4a8 (FUN_100c3190), next +0x5c, prev +0x60. Nothing is
    replaced.
  - FUN_100c33d0 walks that list from the head (called by FUN_10096640 -> FUN_10093e30, not by the event VM): each
    entry's message goes through states 0 to 2 (FUN_100c2fb0 / FUN_100c2fc0, around FUN_100c1190 and
    FUN_100c1650), then FUN_100c3480 hands it to the log window (FUN_10129090) or to FUN_100c3170 and returns 1,
    and FUN_100c3290 takes it off the list. Entries go in list order.
  - Op 0x23 is FUN_100b2dd0: it goes on when DAT_104893b8 is 0, yields at 1, and at 2 ends the event as cancelled
    (DAT_104881e4 = 1). FUN_10127e00 takes one entry off a log window's list and zeroes the flag only when that
    list is empty; FUN_10127e90 empties a list and zeroes it; the event's start (FUN_100aed00) zeroes it.
  - The event's end FUN_100ae3f0 calls FUN_100ae3a0 -> FUN_10129330: FUN_10127e90 on both log windows and
    DAT_104893b8 = 2. It does not touch the DAT_1048b4a8 list: FUN_100c3220, which frees it, is called only from
    FUN_10093b70 (the teardown that deletes every entity). So a message made in the event's last ticks and not yet
    handed to a window is handed over after the event.
- Ours now: `State::queued` in client/event.rs holds the messages made while one is up, oldest first; the close of
  the open one shows the next, and the script's op 0x23 goes on only when none is left. At the event's end the
  messages none of whose pages reached the log go to `loose_msgs` (the lines the server sends outside an event,
  s2c 0x03B), after that queue's own clearing, and are shown and logged from there under the event's actor. A
  message with a page already logged ends with its event, as before. One queue of whole messages in place of
  retail's list and the windows' own lists is ours.
- A speaker's mouth starts when its message shows, not when the script makes it (ours: the close of the message
  before it stops every mouth).
- The windows, read after the first version of this entry (the two message windows `menu_rem4line` /
  `menu_rem4li2`, their managers at DAT_104e3308 / DAT_104e330c):
  - FUN_10129090 hands an entry to both managers (FUN_10127d80). Its first page is put into the window's one list
    of lines at once (FUN_10128050 -> FUN_10137a70), whatever entry is current, and written to the chat log then
    (FUN_10137a70's own FUN_10129090 call). The window draws four lines from its cursor (FUN_10137f40). So several
    entries handed over together are in the window together and in the log at once: retail does not page entry by
    entry.
  - What a page waits for (a key, a time) is the manager's (+0x20, +0x28), not the entry's, written by the page
    last parsed (FUN_101280f0). The key (FUN_10127d10) or the timer (FUN_10127d30, from the window's update
    FUN_101380d0) moves on through FUN_10127f20: the current entry's next page, or the next entry (FUN_10127e00),
    and the window closes when the list is empty.
  - Ours differs here on purpose: one whole message has the window at a time and each waits for its own key or
    time, in the order made. The log gets the same lines in the same order; on screen, lines retail would show
    together come one after another. Retail's consequence that a later entry's page changes what an earlier one
    waits for is not ours.
  - The auto-advance (op 0xb4 5, FUN_100b0a00) is each window's +0x60, sent as message 5 on every update
    (FUN_101380d0). It is cleared by op 0xb4 5 1, and by FUN_10137900 from the window's close (FUN_10137eb0), which
    runs when the manager's list has emptied (FUN_10127e00) or at the event's end (FUN_10129330): not when one
    message closes with others behind it. Ours cleared it at every message's close, the same thing while there
    was one message; it is now cleared when the last one closes. event.rs named FUN_10136cd0 / FUN_10136ab0 for
    this, which are another class's code in this build.
- The event's end. Op 0x21 (FUN_100b34e0) sets DAT_10481672 and DAT_10481aa0 = 1 and yields. In FUN_10096640 the
  order is: the DAT_10481aa0 steps (1 -> 2 -> 0, held while an actor's end handler is pending, FUN_100bd0e0); the
  actors' scripts; FUN_100ae960 -> FUN_100ae3f0 once DAT_10481aa0 is 0; then FUN_10093e30 -> FUN_100c33d0.
  FUN_100c3480 only arms an entry on its first call and hands it over on a later one. So lines said in the tick
  of op 0x21 are still in the first list when the event ends the frame after, and are handed to the windows
  after it: they outlive the event, as ours. Where the end waits (an end handler, the c2s 0x05B not yet sent)
  they reach the windows first and FUN_10129330 clears the windows, but their first pages are in the log by
  then. Either way the lines reach the log, as with ours handing on every line not yet logged.
- Unread, and it is the reading that is missing, not the code: how a message of several pages moves the window's
  cursor against the four-line step (FUN_10137960, called from FUN_10163b30, and the class at vtable 0x10334b40);
  and the caller of FUN_10096640 (0x100106cc), so "once a frame" is from its use of the frame's time. Neither
  bears on what this change does.
- dat/event_ops.rs named FUN_100b0470 / FUN_100b0570 / FUN_100b1140 and DAT_10475800 for ops 0x1d / 0x48 / 0x23,
  which are other code in this build; the three descriptions now name the functions above.
- A cancel with messages waiting (review of #423). The first version's cancel went through `close_msg`,
  which shows the next message: with A open and B, C behind it, B came up for a frame and had its first page
  logged, the event ended on the next tick (op 0x23 at flag 2), B went with it and C was shown after.
  - Retail: the window's key handler FUN_10138030, on key 6 while DAT_10486c20 is 1, calls FUN_10127e90 (the
    window's whole list emptied, the window closed) and sets DAT_104893b8 = 2. It does not touch the DAT_1048b4a8
    list. So the lines already handed to the window leave the screen, their first pages in the log since the
    hand-over, and the ones not yet handed over are handed over after the event, as at any end.
  - Ours now (`State::cancel_open`, `World::cancelled_msgs`), to match retail: the cancel takes the open message
    and every one waiting behind it. None of them is shown; the first page of each waiting one is written to the
    log at the next HUD pass, after the cancelled message's own pages, in the order made. That is what retail's
    log holds after the same cancel (each entry's first page, written at its hand-over to the window), and its
    screen (the window closed, nothing after).
  - The decision (2026-12-04): match retail. A
    first version kept the waiting messages and showed them after the event, each as its own window; that was
    ours, not retail's, and is gone.
  - Not reproduced: an entry retail has not handed to the window yet when the key comes (made within the last
    frames: FUN_100c3480 arms an entry on one call and hands it over on a later one) stays in the DAT_1048b4a8
    list and is handed over after the event, with all its pages. Ours logs its first page like the others'.
- Tests: client::event::tests::messages_wait_in_order, unwaited_lines_outlive_the_event,
  cancel_takes_the_waiting_messages.
- Seen in game (before the cancel change, which is not seen in game yet): the Ephemeral Moogle's two
  lines, then one "You have stored ..." line per element traded, in the script's order, with the right totals;
  dialogue paged with a key and a cancelled one as before.
