## Auction search: reply types 4 and 6 (2026-12-22)

- FUN_100e1c30 (30261102_0) picks a search reply's reader by `kind & 0x1f` through the byte table at 0x100e2820
  (index kind - 4, 0x12 entries, read from the DLL): 4 and 0x15 go to the list reader FUN_10106e20, 5 and 6
  to the history reader FUN_10106f30, the rest to neither. A second dispatch in the same function (table 0x100e2840)
  maps them the same way.
- LSB answers both history forms (request types 5 and 6) with reply 5 and lists with 0x15. We read only those two, so
  a history that came as 6 showed as empty ("No price history"). Both readers now take both types (net/search.rs
  ah_decode; test auction_payloads).
- Inferred: 6 is the reply to a stack's history (request 6), as the request type is mirrored. Type 4 not seen yet.
