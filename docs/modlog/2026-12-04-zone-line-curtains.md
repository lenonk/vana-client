## Exit Markers: zone line curtains (ours, 2026-12-04)

- Exit Markers 1.1.0 adds Marker Style (Outline, the old look and still the default; Curtain; Both) and Curtain Height
  (1..8 yalms, 3). A curtain is one sheet standing along each zone line box's long middle: columns at most 1 yalm apart,
  each set on the floor under it once per zone line and zone (so it never moves as we walk), rows from the floor (clear)
  to 0.6 up (brightest, half the colour's alpha; 0.4 for heights under 3, so a bump between columns cuts the sheet where
  it is still faint) to the height (clear), and 3 yalms of fade at both ends. No texture and no animation. The idea is
  VanaCore's zonelines=fill; nothing of its code was used.
- The floor: `game.floor` from a yalm above the box's middle. It falls back to the nearest surface, which for a column
  inside a gate's wall is the wall's top above us (South Gustaberg's Bastok Markets gate: -5.14 against the road's
  0.77), so a floor above where we asked is dropped. Such a column asks again from the box's top (ground rising across
  the box). A box can be wider than the road through it, its ends in the walls (Windurst Woods to East Sarutabaruta:
  10 yalms long, the road about 3, a wall slope 4 yalms above the road under one end): the curtain starts from the
  column nearest the box's middle that found a floor and walks out both ways keeping each column within a slope of 1
  plus half a yalm of the last one kept, up to the first that is not; every other column takes the nearest kept
  column's floor, so the sheet's ends run into the walls instead of climbing them. A box with no floor under any
  column (over the void) gets no curtain in that zone.
- A curtain once drawn stays drawn until 10 yalms past Marker Range, so one at the edge never pops on and off. Outline
  keeps 1.0.0's plain range (its output is unchanged).
- New host call `draw.quad` (client/lua/draw.rs): four corners with a colour each, two triangles in the mods'
  world-shape triangle pipeline (tested against the scene's depth per pixel, no writes, alpha blended, both sides).
  `draw.image` was not used: it draws with the HUD at one depth per 8 x 8 piece, so pieces where a sheet meets the
  ground would pop on and off as the camera moves.
- Off (the mod disabled, as standard mods are until turned on) draws nothing: output unchanged. Every adapter draws it
  the same way (the mods' world shapes), and only when the player turns it on.
- Checked live (throwaway LSB stack, the Bastok Markets gate, photo camera on a frame-locked path, hour 12, 60 fps
  recordings): WCAG general-flash counts per pixel (swings of 0.10 relative luminance) and one-frame blips for the whole
  view match two curtain-off runs within run-to-run noise (orbit: pixels over 2 swings a second 28.16 % vs 28.15 / 28.25
  %; walking through it 31.43 % vs 31.88 / 31.94 %; still camera inside the curtain's footprint 112 vs 172 pixels, the
  character's idle motion behind it). GPU: the world-shape pass at most 0.12 ms a frame (RTX 3060, 1280 x 800, the sheet
  over 7 % of the view); frame totals within noise.
- Tests: exit-markers/tests/curtain.lua (Outline draws only the outline; the curtain along the middle, clear at the
  ends, the top and the ground line; a wall's top not taken for the floor; ground rising across the box followed; a box reaching into a wall stays on the road; rows
  rising at every height; peak alpha at most half the colour's; the floor asked once, not again as we move; a curtain's
  range kept 10 yalms past once shown, Outline's not; asked again in a new zone; nothing drawn when off),
  lua::draw::tests::quad (corners, per-corner colours, the two triangles, the errors).
