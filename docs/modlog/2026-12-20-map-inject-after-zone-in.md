## A mod's packet injected before the zone-in waits for it (ours, 2026-12-20)

- Seen in game (the user, 2026-12-20; read in the client's log): twice a warp from a home point or survival guide
  ended at the character screen. Each time a mod (the map mod's Map Point Requests, 1 s after an event with such a
  point ends) injected c2s 0x114 as the warp's zone change came: the client sent it in a datagram of its own 43 ms and
  169 ms after the new session's login (0x00A), before the server's answer. The server answered the login twice ("a
  repeated zone-in ignored"), and its reply to our first datagram after the zone-in was 0x00B state 1, a logout. A
  third time the 0x114 also went early (42 ms after the login), the server answered once, and the zone-in held. Later
  the same day a zone line into the Mog House (0x00B state 3) ended the same way: another mod (gearshift) injected c2s
  0x051, an equipment set, which went alone 0.2 s after the login's retry and before any answer; the server answered
  both login datagrams, then sent 0x00B state 1 to our first datagram after the zone-in. So an early mod packet came
  in all three failures and in one that held: a correlation, not a cause traced in the server.
- Ours: `client/net.rs` `Session::commands` sent a mod's own batch (`NetCommand::SendBatch` with session 0, from
  `packets.inject_out`) at once, while the timer's datagrams (`send_due`) wait for the zone-in. Such a batch is now
  held in `Session::early` until the session's first timer datagram after the zone-in has gone and is back from the
  hooks, then sent at once in the next datagram (which also carries what is still unacknowledged), so the zone-in's
  0x00C / 0x011 go first. That holds at the first login from the character screen too. After that an injected batch
  goes at once, as before, unless a batch of ours is at the hooks or an older one is still held: then it waits and
  goes after them, where before it could overtake them. A batch held when the session ends (another zone change, a
  logout) is not sent.
- Retail (30261204_0) holds nothing back: its connect FUN_100fa000 clears the whole session, the send queue included,
  FUN_100fab40 builds every datagram, the login's in connection states 1 and 2 too, from what is queued
  (FUN_100fdd40), and the send gate FUN_100fc510 does not look at the state. So a packet its game queued before the
  zone-in would go with the login; which of its senders can run in that window was not read. Holding a mod's packet is
  ours.
- Checked by the test `injected_before_the_zone_in_waits_for_it` (a session against a local socket: nothing sent
  before the zone-in or before the timer, then the timer's datagram and the held one, then an injected batch at once,
  then one held while a batch of ours is at the hooks and sent after it).
- Seen in game (the user, 2026-12-20), with a throwaway test mod that injected c2s 0x114 from its `on_in(0x00A)`
  hook, that is at the zone-in's s2c 0x00A, before the client's first datagram after it. With this change, two
  home-point warps (zones 289 to 230, 230 to 231): the client's first datagram after the zone-in carried 0x00C, 0x011
  and the rest of ours and no 0x114; the 0x114 went in the next one; one zone-in answer, no logout. On the same
  build with this change's four commits reverted, the same warp (231 to 230): a 0x114 went alone 42 ms after the login,
  before any answer (not the test mod's, which came at the answer; which mod's was not traced), then both again
  before our 0x00C, the server answered the login three times ("a repeated zone-in ignored" twice),
  and its reply to the datagram carrying our 0x00C was 0x00B state 1: back to the character screen. Not checked:
  the Mog House zone line and the first login with the test mod (it loaded after those zone-ins).
