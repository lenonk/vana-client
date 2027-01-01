## Intermediate language slots (2026-12-21)

- Compared file IDs from the English language table in the 2019 installer and the installation reporting
  30251101_2 in patch.cfg. Slots 0x00 through 0x54 agree. File 55742 occupies 0x55 in the latter. Slots
  0x55 through 0x6b of the base match 0x56 through 0x6c of the latter.
- The emote file 7025 is at 0x63 in that layout. The current retail mapping selected 0x65 (7029).
  Reproduced with the installed files in dat::battle::tests::emote_lines. The wave line read "charm".
  With the single insertion accounted for, the wave and both pronoun checks pass.
- Confirmed for the English table. Other languages and unrelated builds remain unverified.
