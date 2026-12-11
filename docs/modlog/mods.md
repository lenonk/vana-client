# Mods and DAT packs

DAT overlays, the mod manager, our upscale pack, the Lua mod layer and its API, the standard mods.

Part of the RE journal; [MODLOG.md](../../MODLOG.md) is the index of every area.

## DAT overlays, merged per chunk (ours; 2026-10-22)

- Chunk kind names (FFXiMain table 0x103542a8): 0x05 Generater, 0x1c Mzb, 0x20 D3s (texture), 0x2e Mmb, 0x2f Weather,
  0x31 Msb (menu sprite sheet), 0x36 Rid, 0x3d Sep, 0x4a Sph, 0x5d Bp (bump map).
- What the packs change against the 30261006_0 stock files (chunks keyed by folder path, 4cc, kind, n-th): AshenbubsHD
  Prime (Nov 2021, 33,671 DATs) D3s only plus 3 Sep that are stale; Amelila upscale 01 / 02 D3s plus a few stale
  Mmb / Weather / Sep / Mzb / Rid; Amelila megapack 2019 D3s and 278 Bp, and many chunks stock no longer has (the
  files were restructured since); Remapster and xiPrime menus D3s + Msb. So only D3s / Msb / Bp are taken from mods.
- 239 AshenbubsHD files and 109 Remapster files are at paths no current VTABLE / FTABLE entry points to (dropped or
  moved since 2021; Remapster's extra maps), so nothing loads them.

## Mod manager: the Mods page and installing packs (2026-10-25)

- Settings has an eighth page, Mods (client/modsui.rs, the page code in settings.rs), drawn as the other pages: the
  installed packs in priority order ("n. folder"), each with conf3win's ON / OFF / Move (the red marker under the
  state); Move carries the pack with Up / Down, Enter places it, Escape puts the order back (as the item list's
  Manual sort); then the archives found, each with Install. Seven rows show, a scroll bar beside them. Changes go to
  config `mods` and take effect on restart (the overlays are built at start).
- Packs (crate::modpack): zip (zip crate, deflate / deflate64 / lzma), 7z (sevenz-rust2; a solid block's unwanted
  entries are read through, as the reader does not skip them) and rar (unrar) in the mods folder, Downloads and the
  folders right inside it, read off the UI thread. Only game files are taken: DATs from their ROM* folder on
  (ROMn/dir/file.DAT), root .ani / .cur by lower-case name. Two copies of one DAT: the deeper wins (a sub-pack over
  the main tree, as the megapack's); of a root file the shallower (the pack's cursors, not the variants in its
  folders). An archive counts as installed when a folder carries its name in `.source` (written by the install) or
  holds 16 sample files at the same sizes (packs installed by hand). Install unpacks into `<slug>.partial`, renames
  it to the archive's slug and puts it first, on.
- Checked against the user's eight packs (install_mods.py's folders): the same file counts, the 7z tree byte for
  byte, and none offered again.

## Mod manager: sound overlays (2026-10-26)

- Not retail (XIPivot serves sound files too). The audio loader's roots: every enabled mod's `sound`, `sound2` ..
  `sound9` / `win` in mod priority order, then the game's (audio/format.rs `sound_dirs`): a mod's
  `sound/win/se/se001/se001234.spw` or `sound/win/music/data/music108.bgw` replaces the game's file of the same
  name. Effects stay cached per id for the session; a mod change applies to sounds not yet played.
- `config::enabled_mod_dirs` (FFXI_NO_MODS respected) is now the one list for the DAT overlays and the sounds. The
  cursor pack already came through `DatIndex::root_file` (client/mousecur.rs).
- Checked: with the user's 8 mods (none has sounds) the title music still starts.

## Our upscale pack: every texture through Upscayl Standard 4x (2026-10-27; not retail)

texpack.rs (`tex-export`, `tex-pack`), the user's pick of model (upscayl-standard-4x) after a comparison page.
- tex-export: every stock IMG chunk (DatIndex::open_stock: no mods) once by an FNV key over size and pixels, as PNG,
  with manifest.tsv (file id, chunk, key, name): 131,017 chunks in 47,911 files, 33,363 unique images (762 Mpx);
  files with images named menu* / font* / cntg* / map* / ex3_* left out (pixel-cell UI, fonts, Primer pictures,
  maps), and images whose 4x passes 4096 a side.
- Upscayl CLI (/usr/share/upscayl/bin/upscayl-bin) leaks RAM per image (4.5 GB after 14k in one folder run):
  ~/ffxi/lab/scratch/upscale/tools/batch.py runs it per 1,500 hard links (it skips symlinks), ~150 s a batch.
- tex-pack: each manifest file rebuilt from the stock one with its images re-encoded (texpresso ClusterFit; DXT1 for
  a DXT1 original, else DXT3 with the alpha halved to the PS2 scale the client doubles), every encoding cached by key
  (files share images), ids sharing a file built once, built files kept (resumable). A chunk's size field is 19 bits
  of 16-byte units (8 MB): 26 images (4x of 512 x 1024 DXT3 and up) are halved until they fit (zone 100 broke before).
- Result: ~/.local/share/vana-client/mods/vana-upscale, 35,770 DATs, 29 GB, every file's chunk walk checked. The
  overlay takes its IMG chunks by name like any pack; it joins the Mods list disabled at the bottom.
- Compared in vana-client (zone-shot / char-shot / npc-shot with FFXI_CONFIG copies: stock, the HD packs, ours):
  https://claude.ai/artifact/7GyTPK1BW21D5i8jkZkWmF. Its cost is the HD packs' (4x textures, GPU mips, the upload
  budget).

## Our upscale pack: four wrapped chunks, and the merge passes over broken images (2026-10-28)

- Crawlers' Nest (zone 197, file 297) drew its cave walls and floor untextured (the user's report): vana-upscale's
  ROM/0/76.DAT held "model dav_wf" as an 80-byte stub (header 2048 x 4096, no pixels). A 4x DXT3 of 512 x 1024 is 8 MB
  plus the header: its 19-bit size field (16-byte units) wrapped to 6 units. tex-pack halves such images since
  73b8575, but files built before that were kept by its resume. The merge took the stub over the stock / AshenbubsHD
  image, parse_img refused it, and every model on that texture lost it (92 of 170 models textured instead of 158).
- A scan of the whole pack (~/ffxi/lab/scratch/crawl/scan_pack.py: IMG payloads under 57 + w x h / 2) found 4: ROM/0/100.DAT,
  ROM/0/76.DAT and ROM5/0/27.DAT (dav_wf), ROM4/0/20.DAT (riz_wf01). Rebuilt with tex-pack (the four removed, halved
  now); the broken copies are in ~/ffxi/lab/scratch/crawl/broken_backup.
- dat/overlay.rs merge: a mod's D3s chunk too small for its size (or with a bad size) is passed over, so the next
  mod's or the stock image stays (image_ok).

## Remapster's 109 orphans are duplicates at old paths (2026-10-29)

- Correction to "DAT overlays, merged per chunk" and "Extras: target distance ...": Remapster's 109 files at paths no
  current VTABLE / FTABLE entry points to are not extra maps. Every one carries the image name of a stock map:
  `ex_data_m_121_00` (zone 121, floor 0), `ex2_datam_009_07`, `ex3_datam_072_08`, `ex4_datam_175_03` ... The name is
  the zone id and the floor. Each matches exactly one stock file in FUN_101ef690's map ranges (0x14c0.., 0xd02f..,
  0xd417..).
- The paths are an older layout: Zi'Tah's map is file 5608 at ROM/282/123 today, and Remapster has it there and again
  at ROM2/16/84; whole folders of that layout (ROM4/3) no longer exist in the install.
- Seen side by side: the same frame, grid and compass, Remapster's drawing more detailed.
- 41 zones: Pso'Xja 16 floors, Arrapago Reef 11, Alzadaal 11, Aydeewa 7, the Zilart caves and the [S] maps.
- `tex-dump --file PATH` reads any DAT by path (a mod's too).
- Each is byte-identical to the file Remapster also ships at the map's current path (sha1 of all 109 pairs), so nothing
  is missing: the pack carries the old layout beside the current one. They stay unread, as they should.

## Our upscale pack: dithered glows and DXT3 banding (2026-10-29)

- Seen live at dusk in East Ronfaure: a translucent checkerboard over the San d'Oria gate. Not the renderer (it went
  with vana-upscale off, stayed with Lamp Lights off): zone 101's `light   light` / `light   lanp` glows have
  dithered alpha at 64 x 64, which bilinear filtering hides at 1x; Upscayl kept each dither dot as a hard 4 x 4 square
  (and drew an "X" across `lanp`).
- Undithered: textures whose visible pixels are mostly partial alpha (at least half) and whose alpha gradients are
  pixel dither (the share of gradient pixels that are a peak or pit across a row or column, >= 0.25): 2,270 images,
  blurred premultiplied (Gaussian sigma 0.7, float) before Upscayl. Scripts in ~/ffxi/lab/scratch/checker
  (dither_scan.py, undither_lib.py, undither_all.py, apply_undither.py); the earlier upscales in
  ~/ffxi/lab/scratch/upscale/up_dithered.
- That showed DXT3's 4-bit alpha: halved to the PS2 scale a smooth glow has about 8 levels and banded. tex-pack now
  error-diffuses (Floyd-Steinberg) the alpha onto the 16 levels for translucent images (half the visible pixels
  partial). Rebuilt: every translucent image's encoding, 8,898 DATs.
- Offscreen (zone-shot 101 at 20:15 from (80, -64.5, 268)): the halo is smooth, close to stock.

## Our upscale pack: UI sprite textures stay stock (2026-10-29)

- A sprite library's cells (chunk 0x31) address their texture in stock texels, and render/ui.rs divides by the image's
  size, so a texture the pack made 4x bigger showed its top-left quarter: 719 images in 639 files, among them the
  creator portraits (charmake*, files 39631..39758), the event maps (eventmap*), the expansion screens (ex*_data,
  dl_data), faith*, 20th*, 2habi*.
- tex-export and tex-pack now leave out the textures a file's sprite libraries use (texpack.rs `images`); the 639
  files were rebuilt (one still had other images; the rest are stock again).

## Our upscale pack: undithered images lost their colour under alpha 0 (2026-10-29)

- User report: Lower Jeuno's floor around the Home Point drew black (decals over it fine). Not bump mapping (same
  with 0017 off), not the renderer (fine with the mods off): vana-upscale's `model   ground_1` (zone 245, file 345)
  had mean RGB 7 against stock 94, alpha mean 9 in both. The floor draws opaque, so the colour under alpha 0 shows.
- Cause: the undither step ("dithered glows and DXT3 banding") took it for a translucent glow (alpha dither 0.59,
  two thirds of its visible pixels partial); its premultiplied blur divided back to black where alpha is 0.
- Fixed in all 2,270 undithered images (~/ffxi/lab/scratch/checker/fix_rgb.py): colour from the plain upscale
  (upscale/up_dithered) where the undithered alpha is low, from the undithered one at alpha 48 and up, blended between;
  the alpha stays undithered. Their encodings dropped and 4,218 DATs rebuilt by tex-pack.
- Offscreen: Lower Jeuno's floor as stock (zone-shot 245 at 11:30 from (18, -6, 64)); zone 101's gate halo still smooth.

## Our upscale pack: the slim copy for publishing (2026-10-31)

- tex-pack writes whole game files: each packed DAT is the stock file with its images swapped, every other chunk
  (models, motions, the rest) copied from SE's file. The overlay (dat/overlay.rs merge) only ever takes D3s / Msb / Bp
  chunks from a mod, keyed by folder path, 4cc, kind, the texture's name and the n-th such chunk.
- `vana-client tex-slim --pack DIR --out DIR` (texpack::slim, dat::overlay::slim) keeps, per file, the folder markers
  (kinds 0 and 1: 16 and 32 bytes) and the D3s chunks that differ from the stock file's of the same key, and checks
  that the slim copy merges to the same bytes as the full one. mods/vana-upscale (30261006_0): 35,132 files, 27.5 GB
  full, 22.6 GB slim, none failed; the slim files hold only our images and the markers (0.4 MB of them in a tenth).
  Test dat::overlay::tests::slim_merges_the_same.
- LZMA (7z -mx=5) takes the upscaled DXT images to about a quarter (1.89 GiB of files to 0.42 GiB), so the published
  pack fits GitHub's 2 GiB per-asset limit in a few parts. Each part installs separately from Settings > Mods (one
  Mods entry per part; their files don't overlap). `vana-client mod-install --archive FILE --root DIR` runs the Mods
  page's install (modpack::pack_of + install) into another folder, to check a part before publishing it.
- Published as its GitHub release, created with `--latest=false`: the in-app Update reads /releases/latest.

## Our upscale pack: flat alpha levels kept flat (2026-11-01)

- tex-pack dithered every translucent image's alpha (Floyd-Steinberg onto DXT3's 16 levels, "Our upscale pack:
  dithered glows and DXT3 banding"). Art drawn in a few flat levels, like zone 116's river wash 'effect  kaw1' (64 x 64,
  0 / 34 / 68, 18.6 % clear specks), came out as fine noise once Upscayl had softened the speck edges: the specks
  washed out.
- Snapping each pixel to the nearest stock level was tried first and was worse: Upscayl fills the speck centres in,
  so only 2.9 % of the 256 x 256 kaw1 stayed clear (brightest minus darkest river pixels (17, 15, 18)).
- Now a stock image with at most three alpha levels (halved as encoded) is quantized to those levels in the stock
  image's shares: the faintest upscaled pixels take the lowest level (texpack::stock_levels, encode; cached as
  `<key>.bc2q`). East Sarutabaruta at 21:00 with the user's mods: river (53, 47, 60), brightest minus darkest
  (31, 27, 32); before (21, 18, 23); the user's retail screenshot (33, 34, 38).
- 191 translucent stock images qualify (mostly water: kaw1, umi0, miizu, hamon, mizh, ...). `tex-pack --redo KEYS`
  rebuilds the files holding listed keys even when already built (406 files; list in
  ~/ffxi/lab/scratch/water/pack/discrete.tsv). The published slim copy (hd-pack-1) predates this.

## Lua mods: the add-on surveys (2026-11-01)
The bar for the Lua layer (docs/lua-mods.md 1) is that every Windower 4 and Ashita add-on can be rebuilt on it. These
are the surveys' findings it is measured against: counts are add-ons, from scans of their source (127 official
Windower add-ons, 55 community ones and the plugins; 81 official Ashita v4 add-ons, 58 v3, 191 community ones).

Windower 4, by capability:
- Chat: write lines with a mode and inline colours `1F xx` / `1E xx` (86); read every line raw with its mode
  (`incoming text`, 30) and player chat (sender, mode, GM); block or rewrite lines (19: battlemod, enternity strips
  `7F 31` so NPC text advances, timestamp, translate...); the chat line's text (`chat.is_open`, get / set / add input);
  logging to files (Logger, answeringmachine).
- Commands: register (102) and catch unknown words (5); run commands with `wait` and plugin / add-on commands (51);
  `bind` with modifiers and chat-state flags, aliases (6); type for the player with target tokens `<t> <st> <stpc>
  <stnpc> <me> <p0..5> <pet> <ft> <bt> <lastst>` (26); block / rewrite typed lines (`outgoing text`, 7); eval Lua (15).
- Input: keyboard events with block (8: Tab, Yush, Rhombus...); mouse move / buttons / wheel with hit-testing, drag and
  swallowing (11 + the texts / images libraries); key synthesis `setkey` (3). No gamepad API.
- State (getters plus change events): player (70: jobs, vitals, buffs, skills, merits, job points, LS), world (65: zone,
  Mog House, time, weather, moon, chat / menu open, server), entities (43: by target tag / index / id / name, the zone
  name list, models, claim, speed, pet / fellow / target indices, party flags), items with raw extdata (27), learned
  spells / usable abilities / recasts (12), party (16), key items (4), BLU / PUP / MON job data (6), map position and
  `<pos>`, camera matrices (1), the item in the help window; 58 read packets for the rest (pet vitals 0x067 / 0x068,
  party buffs 0x076, lots 0x0D3, XP 0x02D / 0x061 / 0x063, RoE 0x111 / 0x112, widescan 0x0F4, synthesis 0x06F, music
  0x05F, check 0x0C9).
- Packets: read 58 (per packet, raw bytes, `parse` to named fields from 221 layouts, last of each id), modify 7
  (battlemod 0x028 / 0x029, DressUp 0x00A / 0x00D / 0x051, indinope, VisibleFavor, music 0x05F), block 8 (event
  starts 0x034 / 0x032 / 0x02E answered by the mod itself, 0x017, outgoing 0x01A / 0x03A), inject 21 (incoming 0x017,
  0x029, 0x058, 0x05F; outgoing 0x016, 0x01A, 0x029, 0x036, 0x037, 0x03A, 0x050, 0x051, 0x05B, 0x074, 0x096, 0x0F1,
  0x0F4, 0x100, 0x10C, 0x10D); injected packets re-enter the hooks flagged.
- Drawing: text objects (42: font, size, colour, bold / italic, stroke, background and padding, justification,
  extents), images (11: solid rects, PNG / BMP textures from files, tiling), hit-testing and drag with saved places,
  placement next to the native party list / help window, world points projected through the camera (community).
- Storage and time: settings with per-character files (77), files under the add-on folder plus JSON / XML (36), sqlite
  (InfoBar); sleeping coroutines, per-frame events (22), `os.time` / `os.date`, the Timers plugin as a shared countdown
  service (8 add-ons drive it).
- Sound (4: WAV files) and music by rewriting 0x05F (4); IPC between instances (11), command relay, focus switching;
  `open_url` (4), clipboard (3), `execute` (1); community add-ons use HTTP, UDP and native modules.
- Direct actions: equip, item get / put / move / stack / drop, lot / pass, cancel buff, BLU spells and PUP attachments
  set / reset, widescan tracking (13); movement `run` / `turn` / `follow` / `toggle_walk` (community: FastFollow,
  HealBot, Trust...).
- Visuals and engine: entity looks / names / effect bubbles by packet rewriting (DressUp, indinope, VisibleFavor,
  `set_mob_name`), camera distance and pan by memory patch (XICamera), cutscene frame divisor, draw distance, aspect,
  animation rate, footsteps, ambient light, gamma, wireframe; window geometry; screenshots.
- Surprises: handlers may sleep; enternity edits dialogue codes upstream of the dialogue engine; equipviewer decodes
  item icons from the DATs in Lua and boxdestroyer reads VTABLE / FTABLE; the deprecated `action` event is used by 10;
  literal method calls (`'%s':format()`) in 37 add-ons; plugins are used from Lua as services (Timers 8, Config,
  WinControl); 6 add-ons drive NPC menus purely by packets with the native UI suppressed; Treasury randomises its
  delays; GearSwap is a platform (about 17.9k lines and 20 user callbacks).

Ashita, beyond the above:
- ImGui in 103 of 228 v4 add-ons, in two roles: ordinary windows (settings, lists, editors) and a HUD canvas (36
  borderless, background-less, often click-through overlays painting bars, icons and text: XIUI, yunaui, HitPoints,
  statustimers...). The toolkit must offer: windows that move, size and collapse; borderless overlays; auto-size and
  saved places; scroll regions; groups, separators, indent, absolute placement; plain / coloured / wrapped / disabled
  text; buttons, checkboxes, sliders, single-line and numeric inputs, combos, selectable rows (double-click), tabs,
  tables (borders, fixed / stretch columns, frozen header, scrolling); tooltips (57 add-ons, about 700 calls: the most
  used interaction) and the "(?)" help marker; colour pickers; item and status icons; progress bars; trees and
  collapsing headers; popups and modals; per-widget style; font scale; text measuring; hover / click queries; custom
  drawing (lines, rects, circles, triangles, polygons, images, gradients, clipping). A few need right-click menus,
  menu bars, multi-line input, radio buttons, invisible hit areas, image buttons, sortable / resizable columns, long
  virtual lists, mouse drag deltas, keyboard focus. Never used: docking, list boxes, multi-select.
- Behaviours that are not widgets: hide the whole layer, hide while a game menu or event is open (XIUI reads the open
  menu's name), click-through, never steal focus (21-23), per-character layout, clicks kept from the game.
- Render tweaks done by memory writes today: scene and mob draw distance, aspect, frame divisor, clear colour, ambient,
  wireframe, mipmaps, cel shading (toon), game font replaced; per entity: visible / occlusion / translucency, tint,
  name, name colours, own name hidden, model size, race / face / look, appearance copy, doors open; camera distance,
  battle distance, pan speeds, battle rotation range, first-person / locked flags; weather and music overrides.
- Native UI by memory patch: hide the party / alliance lists, target box, cast bar, compass, clock, connection info,
  chat windows, macro bar, the whole interface; all maps, compass enemy dots, Mog House or auction house anywhere,
  commands while dead, IME, language filter, trimmed spell list, AH colours, chat history size; delays removed (AH,
  chat, macro bar, equip sets, job change, engage lock, JA wait); open menus by command, advance dialogue, drive the
  AH window from a better one (ahpro sends no packets), set any game config value.
- Automation: commands from code (65), run macros, target, move / follow, widescan tracking, NPC menu flows (Porter,
  Oseem), item management (Bellhop, Packer, sellit), combat helpers, equipment engines (LuAshitacast), multibox
  (Multisend, Servo, SendTarget, cureplease).
- Sound: WAV / MP3 with volume, the chime (`YmSePlayChime`), BGM override and mute. IPC: add-on events
  (`RaiseEvent`), shared memory between clients, focus by character name, UDP / pipes / memory-mapped files to tools.
  Network: HTTPS GET, UDP, TCP, open URL (9). OS: window geometry, borderless, focus, hide from capture, clipboard (5),
  run programs.
- FFXiMain memory: 86 read it, 37 patch it, 16 call its functions, 12 load DLLs. With no FFXiMain each use must become a
  named call; the checklist: open menu name, event / cutscene active, interface hidden, chat log expanded, user camera,
  Vana'diel time, weather, zone / sub-zone / zone flags, BLU and PUP sets, macros (books, pages, lines; run / stop /
  set), special targets (`<bt>`, `<ht>`, `<r>`, `<lastst>`, `<scan>`), last teller, inventory loaded, the render and
  native-UI items above, and the actions advance dialogue, open a menu, set a config value, play the chime, track an
  entity, set target, drive autorun / follow.
- Packets at depth: 106 read incoming, 44 modify, 33 inject (fake server packets too: 0x04C opens the AH, 0x0B4 sets
  filters), with chunk-level ordering for gear engines (equips ahead of a held action, then release it). The most read
  packet is 0x00A (55 add-ons), mostly to see zoning; `login` / `logout` / `zone_change` events remove that.
- World-space drawing with depth (ZoneLines, HitboxDisplay, songcast, ScentHound...): lines, rings, boxes, quads and
  text in world coordinates, plus world-to-screen; 8 read the view / projection matrices.
- Controller input (tCrossBar, cBind) waits on gamepad support.

Lessons from other games' mod layers (BG3 Script Extender, WoW, Skyrim, Factorio) are in docs/lua-mods.md 2.

## Lua mods: the /lua gate, budgets and paths (ours, 2026-11-02)

- /lua grant, revoke, run, set and watch run only from the player's line (the chat line, a macro the player ran).
  A mod's line reached textcmd::run untrimmed, so `commands.run(" /lua grant <own id> exec")` or a bind line with a
  leading space passed as the player's. lua::run_line trims a mod's line first and queues a line for the mods with
  its source (Op::Run, bind lines, a macro started by actions.macro: Macros::start_for_mod, a chat line submitted by
  an Enter a mod pressed: Host::synth_enter). actions.macro_edit refuses a /lua line (lua::lua_line: any leading
  slashes, any case), since the player runs macros. A bind's text is trimmed as stored.
- (2026-11-03) /lua load, unload, reload, hide and show from a mod's line need the mods permission (Windower and
  Ashita add-ons load each other): commands.run raises the permission error and Op::Run carries whether the mod holds
  it (From::Mod / Bind { mods }); a bind line needs it too. A macro a mod started and a chat line it submitted name no
  one mod and never may. The player's lines are unaffected.
- wait_until: the test runs on the game thread each frame, under FILTER_CAP (20 ms), with the deadline it found
  restored after and its time added to the mod's frame time. A test that errors or runs past the budget ends the
  handler with that error (it was resumed as passed, the error dropped).
- The mod's files (vm::inside, for require, fs.read's fallback, fs.exists, fs.list, audio.play, hud images and
  chat.icon): a relative path, no `..` or `:` part, and no symbolic link (or junction) below the mod's folder; the
  folder itself may be a link. require refuses a name with `..`, `\` or `:`, or starting with `/` or `.` (a leading
  dot made `/tmp/evil`). The mod-data side (runtime::no_links) checks from mod-data down; mod-data may be a link.
- `__gc`: lgc.c GCTM runs a finalizer with `L->allowhook = 0`, out of the budget hook's reach, so a finalizer that
  loops hangs the client when the object is collected or the mod unloads. The prelude's setmetatable refuses a
  metatable with a raw `__gc` field (lua_setmetatable marks an object for finalization only when the field is there
  at that call).
- mods.call refuses a suspended mod ("mods.call: X is suspended"). An injected whole packet goes through `fit` (padded
  to a word, its size field set).

## Lua mods: string patterns keep to the time budget (ours, 2026-11-02)

- C's lstrlib matcher runs no VM instructions, so the count hook (every 10,000 instructions) never fires while it
  backtracks: `string.find(string.rep('a', 40000), '^.-.-b')` takes about 3.6 s (n squared), unanchored much longer;
  C's plain find (lmemfind) is quadratic too.
- client/lua/pattern.rs is a port of lstrlib.c 5.4's find / match / gmatch / gsub, function by function, checked
  against the vendored lstrlib in tests (fixed cases and 4000 random patterns). Every 4096 units of work (a match
  step, a pattern byte of a set, an output push, 256 bytes of a back-reference compare or of output) it checks the
  mod's deadline: past it the call fails with "ran past its time budget". A plain find is a linear search (memmem).
- The four are C closures (`raise`) over their Rust halves: a failure comes back as values and is raised there as
  lstrlib raises it, so the error is a string, luaL_where's position at the caller's line (kept under a tail call,
  as for any C function), argument errors through luaL_argerror (the name as called, a method's self). An error of a
  replacement function passes on as its message (mlua's traceback cut off); a non-string error value becomes its text
  (C keeps the value). gsub's output is held to what is left of the mod's 64 MB.

## Lua mods: a replaced image's old texture is freed (ours, 2026-11-03)

- `hud.image` and `draw.image` key a texture by mod, path and a hash of the file's bytes (`hud::load_png`), so a
  changed PNG uploads anew after a reload. A new version of a mod's image now marks the same file's older contents
  stale (`GameUi::image`), and `GameUi::render` frees a stale texture (`UiRenderer::drop_image`) once the frame's
  batch no longer draws it, so editing and reloading doesn't pile textures up in GPU memory, while two versions of
  one file drawn at once (changed on disk between two calls without a reload) both keep their pixels.

## Lua mods: the lobby reloads only lobby mods, and drops the character's settings (ours, 2026-11-03)

- A watched world mod saved on the lobby screens was loaded there without a world (its load ran with no game state),
  and login then skipped it as already loaded. Before login, `watch_upkeep` now reloads only mods with
  `lobby = true`, read from the manifest as saved. A world mod saved there waits for the world: it is reloaded (or
  loaded, if it is watched but not enabled) once logged in, unless login already loaded it from its saved files. A
  running lobby mod whose manifest drops `lobby = true` unloads and waits the same way (Devin review of #116).
- After logout the lobby mods kept the last character's character-scoped settings (`settings.get`). They now go back
  to the account's settings and the defaults, as before login. Both from the Devin review of the upstream merge
  (PR #112).

## Mod overlays: the merged cache shared by threads and clients (ours, 2026-11-06)

- dat/overlay.rs resolve keeps a merged DAT per id and sources (`<id>-<hash>.DAT` in ~/.cache/vana-client/merged).
  Threads, and clients with other mod lists (a test config, a second client), share the cache: each writer builds
  under its temporary name (pid and a counter) and renames it into place; a failed rename takes the build another
  writer put there. The build being made is never removed, the newest other build of the id stays (another config's),
  older ones go, and a temporary file left 10 min goes.
- Test overlay::tests::shared_cache_builds_stay_readable: two configs, eight threads, every read whole. *(inf: the
  parallel test run's rare ground test miss on zone 230 came from a build removed under its reader.)*

## Mods' commands on the chat line (ours, 2026-11-08)

- User: "Installed mod's chat commands need to be effectively communicated to a player" (retail's text commands
  were never discoverable either). Replaces lenonk/vana-client#132's command lists in the mods' descriptions; follows
  Steven's proposal (akreao.github.io/vana-client/mod-commands) for the shape, /lua help, the forms in the hint and
  the off-mod line (user: take his ideas where they are better).
- mod.toml `[commands.<name>]`: `help`, `args` (the main form's words; left out when the command only has `forms`),
  `forms = [{ args, help }]`. manifest::Command::forms lists them (the main one first, a form's help else the
  command's). A name may not be `lua` (parse) or a game command (the mod does not load). The 51 bundled mods declare
  their 78 commands and 73 further forms, from #132's lists checked against each mod's code;
  lua::tests::bundled_commands_declared keeps declared and registered names equal and every form helped.
- client/cmdhint.rs: while a line starting with `/` is typed (`//` at once, one slash from three letters: /p, /sh,
  /ma stay quiet), every running mod's form the typed words fit (literal words by prefix, `<x>` / `[x]` any word,
  past the end only after a placeholder), those meeting more literal words first, over the chat line where the
  auto-translate list goes, each with "mod · help". Up / Down pick (only while two or more show; otherwise the line
  history's), Tab puts the pick's fixed words on the line (again: the next pick), before the auto-translate list's
  Tab. Classic: a framed list on a dark backing; modern: an opaque panel (modern/chat.rs).
- `/lua help`: the mods with commands, by id; `/lua help <mod>` its forms, `/lua help <command>` one command's
  (`//help` the same unless a mod registers help). "No mod command x." names the installed mod that declares it when
  it is not running, else the nearest command (prefix, else two edits). commands.usage(name) gives a mod its declared
  forms as lines; mods.installed() gives each mod's command names. The Mods page's details and the catalogue's
  (catalogue/mods.json now carries each mod's `commands`) list a mod's commands (modpack::with_commands).

## The Mods window (ours, 2026-11-08)

- User: "I like Steve's form designs" and "Full Mods window": Steven's design (akreao.github.io/vana-client/
  mod-commands) in the modern UI. modern/modmgr.rs. The Settings window keeps one Mods entry (a summary: Lua mods and
  DAT packs installed / on, updates; Enter or its button opens the window, as Controller opens padwin); its old DATs,
  Mods, Standard Mods and per-mod pages are gone from the game (the title screen's Settings keeps its DAT Packs and
  Mods pages, which modern/config.rs mods_page still draws, the Mods window's DATs tab and file picker too).
- Tabs: Installed, Get mods, DATs. Installed: the Lua mods (search, ON / OFF tags, "update" where the catalogue has a
  newer version); the picked one's name, version and folder, ON / OFF / Uninstall, description, then Settings (its
  manifest settings, from lua settings_pages: a choice row, or a slider past 8 choices or 4 numbers), Commands and
  Permissions (its `@permission:` rows). Changes go through SettingsUi::mod_changes as the Extras pages' did; the
  app stores only `mods` from the window's SettingsUi (and copies it into the Settings window's, which would store its
  copy back). Get mods: Install from File, the standard mods (Install / Update / Installed), the mod archives in
  Downloads; details at the right. DATs: the old page.
- Commands: every form of the mod's `[commands]` (modpack::LuaCommand::forms) at the left; the picked form's words as
  fields (cmdhint::words, a placeholder keyed by its first alternative, `[x]` left out of the line when empty; a word
  with brackets inside other text is one field typed whole), the line, Run (lua Host::type_line: the chat line's
  path, the mod sees the player's input; off while the mod is off) and Put in Chat Line; then the mod's replies: the
  lines it printed (print, chat.add, its errors) since Run, from Host::printed (the last 64, numbered).
- Typed params (`params = [{ name, type, options, also }]` on a command or a form; manifest::Param, validated: type in
  PARAM_TYPES, an enum needs options): enum options and `also` words as buttons under the field; item, key_item,
  zone, spell, job and player suggest names as typed (gm::Pickers, shared with the GM window: the name tables read on
  a worker once, the party twice a second). Twelve bundled mods declare them (look-changer, auction-desk, bag-manager,
  sell-hand-in, use-all, inventory-hud, chat-windows, warp-helper, loot-rules, music-picker, multibox,
  completion-log).
- Keys: Tab turns the window's tabs (in a form: the next field); on the list typing searches, Up / Down pick, Enter
  or Right opens the page; on the page the kit's stops (header buttons, the sub tabs, rows; Commands: the forms list,
  a stop a field with its buttons, Run / Put in Chat Line), Enter in a field types in it; Escape: out of a field, back
  to the list, clears the search, closes. The window takes every key while it shows (mod.rs input_open).
- /lua mods opens it; /lua settings <mod> opens it on that mod's Settings in the modern UI (classic: its Extras page).
- config::mods_dir follows a test config's mods folder (FFXI_CONFIG's sibling `mods`) as the Lua host's did: before,
  a test run's Mods page listed (and could uninstall) the user's real mods.
- Left: the classic UI's version (Steven: a list like the item list, a submenu ON / OFF, Settings, Commands,
  Permissions; Commands a list whose Enter puts the line on the chat line).

## Gearshift's set builder (2026-11-11)

Issue #230: average players should not need XML or Lua for gear swapping. With no GearSwap, LuAshitacast, Ashitacast or
Spellcast file for the job, Gearshift builds the job's sets from the gear held and wears them (docs/mods/gearshift.md).
All of it is the mod's Lua over the general API; the client gained nothing.

- Item stats (src/build/stats.lua): the item's description and augment lines. Each signed number takes the longest
  known phrase before it (about 300 phrases); a "Word:" prefix starts a context: Pet:, Avatar:, Wyvern:, Automaton:,
  Luopan: go to that pet ("Pet:" counts for every pet), every other (Set:, Latent effect:, weather, days, Unity
  Ranking, Vs. X:) is conditional and not scored, as are "<Element> Elemental ..." lines. The element glyphs U+E000..E007
  (Fire .. Dark) are elemental resistance; an unknown quoted name ("Boost"+5) is that ability's effect (ja:boost).
  Over every armour and weapon record (18,432 in 30261006_0): 99.3% read with no unknown phrase (a test holds 99%).
  Descriptions wrap mid-phrase; lines are joined first.
- Not in the descriptions, so by name: the 75-era elemental staves' affinity (NQ / HQ), obis ("full benefit of the
  day / weather"), gorgets and belts (latent: weapon skill accuracy and damage when the skillchain property's element
  matches; Fotia for any). The rules put them on at action time.
- Sets (src/build/sets.lua): our weights and caps per set (TP: Triple Attack 10, Double Attack 7, Store TP 5, Haste
  8 capped at 25; DT floors -50), every job's full list, ability sets from ja: stats. Weapon skills from
  data/gearshift_ws_gen.py (LandSandBoat data/weapon_skills.yaml and the scripts: kind, wsc modifiers with the Adoulin
  values, element, jobs, skillchain properties; 206), blue magic kinds from data/gearshift_blu_gen.py (126).
- Picks (src/build/pick.lua): the reference per slot is the set's best at the cap (curated in bis.lua, else the
  best-scoring piece in the whole item list the job and race can wear at the cap). bis.lua: 1,496 slots from public
  guides (the sources above each job: BG-Wiki community and gear-set guides for 99, FFXIclopedia, FFXIAH and
  horizonffxi.wiki for 75), each name checked against the item list for slot, job and level; unsourced 75-era staples
  and the 99 "PDT" sets that were engaged sets with DT were left out. A curated name with several items (levels'
  versions) takes the best one wearable at the cap. "Like the best in slot" is the
  share of a piece's set value from stats the reference also gives (its kind of stats, not its amount, so a low-level
  piece can match a level-75 one). The owned pick is the most of those among pieces at least 25% alike, else the
  set's best by its weights; "worth getting" is the same rule over every item wearable at the level. Caps hold
  over the whole set by three greedy passes; a pair of ear / ring slots never takes one piece twice; a sub piece goes
  with its main (a grip under a two-handed weapon). Pure mages (WHM, BLM, SMN, SCH, GEO) swap weapons outside the
  melee sets; the others keep them. Left: pieces that take two slots ("Cannot equip ...": suits, cloaks) are left out.
- The work (src/build/run.lua) runs in one coroutine that yields after 1.5 ms of a frame (mod calls are reported past
  2 ms and stopped at 100 ms): the item list indexed by slot, the job's candidates at the cap and at the level (once
  per job or level change), then one set at a time, the one the window shows first. Only hand picks and the toggles
  are saved (storage.character.builder); every other pick follows the level, so level sync needs no rebuild.
- After review (#236): sets are worn only with the window's Wear These Sets on (per character, off after an update)
  and both settings on; the status set goes on when it changes or after an action (a hand change stays); a cast holds
  its sets for its cast time + 2 s or to its finish / interruption (0x028 category 8 / 12 param 28787); only pure
  mages swap weapons; ammo stays for a bow / gun / crossbow or thrown ammo; the obi takes the weekday's element by a
  day table (game.time().weekday is day order: 0 Fire, 1 Earth, 2 Water, 3 Wind, 4 Ice, 5 Lightning, 6 Light, 7
  Dark), and magical weapon skills pass their element to it.
- Live (Lnxcsfix, WAR 23, nine pieces given by GM): the window in both UIs, a hand pick kept through a relog, Wear
  Now and the idle set worn; WAR TP at 99 references Boii +3, Sulevia +2, Pummeler's +4, Telos, Schere, Null.

## Mod updates from the installed list (2026-11-12)

- User: "I shouldn't have to go to the install page for mods to update them ... there should be an update button
  there, as well as an Update All button". Ours (not retail).
- modsui.rs: `update(id)` installs a catalogue entry with a newer version now, or queues it behind the install
  running; `update_all(lua)` queues every Lua mod's (or DAT pack's) update; `tick` starts the next queued one when an
  install ends (a failure does not stop the queue). `update_for`, `updates`, `waiting` and `queued` answer the pages.
  An install that was an update is put in `updated`.
- SettingsUi::tick: a Lua mod in `updated` that is on (by its scope) is unloaded and loaded again (ENABLED false,
  then true, through mod_changes), so it runs its new files at once. After an install, the classic page's cursor is
  clamped to the rows and buttons still there.
- Modern Mods window, Installed: the mod's header has Update (right of Uninstall) when the catalogue has a newer
  version; beside the version, "X is out", "update queued" or "updating: N%". Under the list, Update All (N) when
  any mod has one: Down from the last row reaches it, Up goes back, Enter presses it; off while every update is
  already queued or running. The cursor goes back to the list when it disappears. Get mods keeps its Update buttons.
- Classic Settings > Mods: an installed mod with an update has a third button, Update (where DAT packs have Move);
  the row shows its per cent while it installs. Below the archives, an "Update all (N)" row with Update All (on the
  DAT Packs page only with two or more, since each pack's update already has a row there).
- Seen live in both UIs (Lnxcsfix; clock and countdowns copied in with an old version mark): Update and Update All
  by keys, each mod unloaded and loaded again after its update. Test updates_and_update_all_row.

## Standard mods: a file change needs a version bump (2026-11-12)

- User report: Gearshift still showed its old command help wording and offered no update. The text was
  fixed in master (#241, #245), but no mod's version was raised, and the client offers an update only when the
  catalogue's version is newer than the installed copy's mark (catalogue::offer). 55 standard mods had files
  changed after their version was last set (#236, #241, #245 and earlier); each got a patch bump, the catalogue
  regenerated.
- catalogue.rs standard_mods_listed now fails, with or without VANA_WRITE_CATALOGUE, when a mod's files differ from
  its committed catalogue entry under the same version, naming each one. catalogue/README.md says to raise the
  version first.

## Gearshift: weapon skill sets first, refused swaps resent, usable gear kept; /equip's other slot names (2026-11-12)

- User report (Nine, RDM/NIN): Vorpal Blade's set sometimes went on only after the weapon skill and then stayed until
  the next trigger. Seen on Lnxcsfix (RDM 75, hand picks: TP Peacock Charm + Morion Tathlum, WS Spike Necklace +
  Tiphia Sting): the builder sent the WS set after the 0x01A (as a spell's midcast); LSB's 0x01A handler enters
  CWeaponSkillState at once (ai_container enterState; the weapon skill itself runs on the next zone tick), and
  charutils::EquipItem refuses main / sub / ranged / ammo while that state is current (until the skill's animation
  time has passed). So the WS ammo never went on, and the restore's weapons or ammo just after the finish were
  refused too; nothing sent them again, so the slot kept the WS piece until the next wear.
- Ours: the builder wears a weapon skill's (category 7) or an ability's (9) set before the action packet; spells and
  shots keep precast before, midcast after. core.worn notes a sent change still unconfirmed after SENT_HOLD (2 s)
  whose slot still holds what it held (was_bag / was_index): refused; core.retry (Gearshift's 0.4 s timer) sends
  each again, up to 4 times. A slot holding something else is the player's change and is left. Seen: Tiphia Sting on
  for the weapon skill; the TP ammo refused once, then on 4 s after the finish.
- User report: an Empress Band or a Warp Ring put on by hand came off about 3 s later with an idle set on. The bag
  scan (every 3 s) put "a" in its signature for an item whose augments were decoded; equipping an enchantment item
  changes its extdata (its use timer), so the signature changed twice (undecoded, then decoded), each rebuilding every
  set, and the status set was worn half built (hand picks only) and again built, over the ring. Now: the signature
  holds the decoded augment lines only when there are some; the status set is not worn while it is being built; and
  a worn item with charges (max_charges > 0) the set does not name keeps its slot until an item use (action category
  5, param = the item id) or until it is taken off. Seen: the Warp Ring kept through four scans; the Empress Band used,
  and the idle Defending Ring back 0.3 s later.
- /equip: FUN_1007b390's slot names come from table 0x1036f7a8 {group, id, slot}: group 0x17 (l.ear, r.ear, l.ring,
  r.ring ...) and group 0x18, which FUN_10153b70 loads from the fixed file 0xd8af (55471) in every language: the same
  16 names, then ear1, ear2, ring1, ring2 (slots 11..14). Ours had only group 0x17, so `/equip ring1 ...` (as the
  Hotbar mod's equip command writes it) was a command error. dat/battle.rs slot_name_alt reads 0xd8af.
- User report after that (0.2.2): the WS set "sometimes doesn't switch at all". Two causes:
  - Gearshift: a bag change (a loot) rebuilt every set from nothing (run.rebuild cleared state.built), so a weapon
    skill before its set came round again had no set and no swap. Now the sets built stay in use until each is built
    again (state.fresh marks those built since the rebuild began; another job's are still dropped), and the set an
    action or the status asks for is built first. 0.2.3.
  - The look: FUN_10095dd0 holds a changed look while its actor is busy (ops 0x1f / 0x20 / 0x59), and a newer look
    replaces the held one. The WS set's look arrives during the weapon skill's hold; if the status set's comes before
    the hold ends, the WS look is never shown, otherwise it shows after the weapon skill. The gear itself is on at the
    server before the weapon skill runs (same datagram, ahead of it); the model is as retail draws it.
- Ours (user, 2026-11-12: "have it print a line"): with the builder wearing sets, a chat line before each weapon
  skill names the set put on and how many slots it changed ("already on" for none, "no set" when the job has none);
  setting ws_line (Weapon Skill Line), on. 0.2.4.
- User report: "Gearshift ran past its time budget", and the log puts nearly every one on a /ws. A packet hook has
  FILTER_CAP (20 ms), and the builder's action hook ran past it with full bags: run.lua read every item record
  through res.item uncached (owned_named looked up every owned piece once per candidate name for the gorget, belt
  and obi), and core.resolve read the worn piece's whole bag once per wanted slot. Stopped mid-way, the hook left
  the weapon skill without its set. Now pick.item caches records, the scan keeps each piece's name, and resolve
  reads each bag once. Measured on Lnxcsfix with 320 pieces in four wardrobes: 19.4 ms before, 1.4 / 1.6 ms after;
  the 3 s bag scan about 2 ms. 0.2.5.
- Review (Steve, #248), 0.2.6: keep_usable froze charged gear the builder itself picked (Maat's Cap in a TP set
  pinned the head for every later set): core.mine now records what we last put in each slot, and only a piece not
  ours keeps its slot. A refusal is retried only if no later wear overtook it (core.gen, bumped by each resolve) and
  it was sent within LOCK (6 s) of a weapon skill or a shot (core.note_action from the outgoing hook), so a
  permanent refusal (NeedDualWield, Requires2HForGrip) prints once. Only using a worn charged piece of the player's
  restores the status set (not a potion). Tests: gearshift/tests/refused_swaps_resent.lua and builder_sets.lua.
- Review (Steve, #249), 0.2.7: core.worn forgets a slot's core.mine entry once the slot is seen without that piece,
  so our piece taken off and put back by hand is the player's (kept by keep_usable).

## Mods test themselves: tests/ in each mod, one harness in the client (2026-11-12)

- User: "MODS ARE SUPPOSED TO BE SELF CONTAINED". The client's lua/mod.rs held 40 tests for 26 repository mods
  and BUNDLED, a list of every mod's files compiled into the test build. Now each mod keeps its tests in
  assets/mods/<id>/tests/*.lua, and the client has one test, `mod_tests`, that runs each file in a fresh VM of its
  mod loaded from its folder (vm::Source::Dir), naming no mod. VANA_MOD_TEST=<id> or <id>/<file stem> filters; a
  filter that matches no test fails.
- What a mod test gets beyond the mod API (TEST, tests only, naming no mod): game_items() (the game's equipment
  records, nil without the game's files), zone_text(zone), source(path) / list(path) (the mod's files), grant(perm),
  window(id).
- The catalogue leaves a mod's tests/ out (catalogue.rs walk), so players never download them and a test change
  needs no version bump. The Suggestions cases moved from client/suggest_cases to the mod's tests/cases; its test
  fakes Skillchain's rules call with a copy of that mod's chain table.
- Gone: BUNDLED, bundled!, bundled_manifest, Host::load_bundled and vm::Source::Bundled (test-only; no build used
  it). The all-mods checks walk assets/mods (repo_mods): repo_commands_declared, repo_commands_unique, repo_mods_load.
- Mod names still in client code (behaviour, left for now): migrate_regime, the timers.* API's mods.call("timers"),
  the edge panels a mod may stand in for (regime, timers, minimap).

## Gearshift: Rare pieces named once per pair, GM-only gear left out (2026-11-24)
- Item flag 0x0002 marks GM-only gear *(inferred)*: in the current item data only the 19 Judge's pieces carry it
  (shield, helm, cuirass, gauntlets, cuisses, greaves, gorget, belt, earring, ring, cape, the swords, bow, arrow, rod,
  minnow, lure, fly), all described "GMs Only". Gearshift's whole-list candidates (references and worth getting) skip
  it; held pieces are still picked.
- Flag 0x8000 is Rare (one may be held). A pair's references (ears 11 / 12, rings 13 / 14) could name one Rare piece
  twice: the curated list gave the left ear and the automatic pass, having put another piece left, gave the right.
  The automatic one (else the second) now takes its slot's next best; worth getting skips a Rare piece the pair's
  other slot already suggests.

## Mod list cells name items; Gearshift's categories and set switch (2026-11-24)
- A list row's `items` ({[column] = id} or {id, bag, index}) names the item in a cell. Modern UI: while the pointer
  rests on that cell (0.35 s, as other tips), the item info panel's body is drawn by the pointer in the pack's
  window_normal frame, 396 points wide (Modern::tip_framed; tip_at is its window_tooltip form). Classic UI: the cell
  under the pointer (column from the classic columns' x) is an item_info_source, so the retail item window shows it
  at mode 0. A bag and index give the extdata (augments) while that slot still holds the id. Seen live in both UIs.
- A row's `tags` ({[column] = {"Rare", "Ex"}}) follow a cell's text: in the modern UI as the item info panel's
  mark tags (items::tag: charcoal, bronze edge, gold text), in the classic UI as the item window's windowps marks
  (293 Aug, 294 Rare, 295 Ex, 296 Temp, 842 Alt; another tag as [text]). Seen live in both UIs.
- Item flag 0x4000 is Ex; Gearshift's Worth getting cells carry the Rare (0x8000) and Ex tags. Its window switch is
  now Enable Gearshift.
- Gearshift lists a job's sets by category (sets.group: weapon skill and ability sets by kind, the rest by name),
  categories in the order of their first set, each keeping the set last picked in it. Wear This Set Off (saved per
  character and job, builder.off) keeps a set from being worn: the status set, an action's precast or midcast set and
  the Movement overlay are skipped with the gear left on, not replaced by another set.
- Gearshift's Match column is now the worn piece's set score over the best in slot's (pick.score; may pass 100%),
  coloured by the same bands, and the slot's alternatives menu shows and sorts by it. It was pick.share: the part of
  the piece's value from stat kinds the best in slot also has, amounts ignored, so Heidrek Mask read 100% against
  Skulker's Bonnet +3 in the TP set at about 40% of its score. The pick itself still goes by share.
- Gearshift picks by score: a slot takes the held best in slot (worn even at a score of 0, as Toutatis's Cape in
  the TP set, whose Sneak Attack and Triple Attack damage the weights do not count), else best_by_score's piece (the
  next best unused when the pair's other slot took it). The old rule, the held piece most like the reference
  (pick.share, at least 25% alike), put a STR+1 MND+1 San d'Orian Ring over Rajas Ring ("Store TP"+5) against Gere
  Ring, whose stats have no Store TP; worth getting went by the same rule and is by score now too. The window's
  Slot column has no icon.
- Gearshift left slots empty when every held piece scored 0 for the set: Suppanomimi reads `AGI+2`, `Enhances
  "Dual Wield" effect`, `Sword skill +5` (no Dual Wield amount in the text), Fugacity Mantle +1 only DEF / AGI /
  Evasion / Magic Evasion, which the TP weights do not count. An unnumbered `Enhances "X" effect` line now counts as
  X+1 *(inferred: the amount is not shown)*, outside a "Word:" context. In the Combat and Idle and Defence sets
  (not Movement) a slot with no pick takes the held piece best by a general table (DEF, HP, MP, attributes,
  accuracy, attack, evasion); not weapons, ammo or element gear (obis, gorgets, belts), and not in action sets, where
  an empty slot keeps the piece on.
- Gearshift 0.2.20, from review: each slot claims its held best in slot before any slot picks by score (the left
  ring, its reference not held, took the right ring's Rajas Ring by score, and the right then had the next best); a
  set's switch no longer forgets the worn signature (turning an unrelated set off and on wore the status set again,
  over gear changed by hand); after a job change to a shorter category the Set dropdown's index goes back to the
  first set, so the dropdown and Wear This Set name the same one. Wear Now wears a set even when it is off (a
  manual press).
- Classic mod windows: classic_places gives each window its room (screen height less its top and 8), and the first
  list shows fewer rows (at least 3) when the page would run past it, the keys scrolling within those. Gearshift's
  page (four dropdowns and choices over a 16-row list) is 600 tall: at a 600-line classic menu its buttons were below
  the screen. The list cell under the pointer is forgotten every frame, not only while the pointer is in the client
  (it stayed after the pointer left the window), and comes before the item lists' cursor as the item window's source.

## Canvas drags say whether the HUD under them is covered (2026-11-25)
- A canvas `drag` / `drag_end` event carries `covered`: whether a window or panel is under the pointer, over the HUD
  there (ours, for mods dropping onto HUD elements). Modern UI: egui's layer under the pointer is above the background
  (tooltips aside), the dragging window included. Classic UI: a mod window's classic rect (classic_places,
  classic_reach) or a game window recorded in win_hits holds the pointer. Older clients leave it out. Hotbars' manager
  drops a library tile on an overlay slot only where nothing covers it (before: only outside its tiles canvas and the
  mod's other canvases, so a release over the manager's builder fell through to the slot under it).

## Mod updates told at login (ours, 2026-11-25)
- Once a login (World is new each one), when the world and the message tables are in (as the server message waits),
  client/modupdates.rs reads both catalogue lists on a thread (catalogue::fetch: GitHub, else the last copy) and counts
  the installed Lua mods and DAT packs offered an update (catalogue::offer Some(true)). Any found: one log line in
  lua::ERROR red, "Updates are available for N mods (Settings > Mods)." (DAT packs: Settings > DAT Packs). Seen live
  (modern UI) with a test list (VANA_MOD_CATALOGUE) one version ahead.

## Mod UI additions for the Hotbars rework (ours, 2026-11-25)
- `textarea` element (lua/window.rs Input with `lines` > 1): Enter breaks the line, Up / Down keep the column
  (line_move), Home / End go to the line's ends, Tab or Ctrl+Enter ends it, Escape undoes it, a paste keeps its line
  breaks. Both UIs draw `lines` rows scrolled to the caret's line (area_rows); modern kit::field_lines.
- Canvas `float = "right"`: at the window's right edge, taking no height; the elements after it narrow until past its
  bottom (classic classic_widths / classic_size; modern: the element loop is a closure run in a narrowed child Ui).
- HUD `top = true`: drawn over every window (modern: a tooltip-order painter; classic: a second pass after the mod
  windows, lua::draw_hud_top) and left out of the hit rects, so drops reach what is under it.
- `ui.prompt(text, buttons, handler, at)`: at "pointer" or {x, y, above}, the window's anchor.
- Window event `context` {x, y}: a right-click on a mod window none of its elements took (modern: the window's drawn
  rect, no canvas right-click in the frame's clicks; classic: no control under the pointer).
- List row `hover` {title, text, icon}, canvas `tip` icon, HUD tip icon: the modern tooltip with the icon beside its
  title (modwin::icon_tip). The classic UI keeps the row's `tip` in the help line.
- `binds.users(key)`: the game's field key functions on a combination from the client's Input table (copied to the
  frame info each frame; client::input::functions_on applies FUN_1011ff30's modifier flags: 0x80 neither Ctrl nor
  Alt, 0x01 Shift, 0x02 Ctrl, 0x04 Alt, 0x08 both, 0x10 either, 0x20 no Shift), named by function_name (Ctrl+0..9
  0x6c..0x75 and Alt+0..9 0x62..0x6b the macros, 0x58..0x61 the macro sets, F1..F8 targeting 0x46..0x4e, 0x10 first /
  third person, 0x1c autorun, 0x30 lock-on, 0x44 /heal, 0x45 walk / run, 0x91 / 0x92 Enter / Esc on the target, ...);
  functions of windows and lists are not counted (a plain `]` binding there takes Alt+] too). Other mods' binds of
  the same combination, and the client's F12 and Ctrl+Alt+Shift+V.
- Hotbars 1.14.0 uses them: the Builder (Type, Name with its icon tile, Target; a Macro's lines in a text area), one
  action a slot run straight through actions.cast / ability / use_item / equip; Copy From's tiles; Assign Keys on the
  bars (right-click anywhere), the Keys tab gone; one tooltip (src/tooltip.lua) everywhere.

## Hotbars: a set per main / sub job pair (ours, 2026-11-25)
- Hotbars 1.15.0 keeps db[main].sets[sub or "-"] (bars) and .pads[sub or "-"] (crossbars). A pair's first use
  starts its set from the old layout: main with the sub set over it (false blanks), the job's one crossbar set;
  src/subjob.lua drops another sub job's actions: a spell with no `levels` entry for the main or the sub job; a job
  ability or pet command not in game.abilities(), only at main level 99 and once the jobs and the list have held for
  2 s (the server's list for the new jobs lands after the change; game files give no job for an ability). Until then
  the pair's set is shown, not saved; the settled list rebuilds the bars and saves it. The old parts stay to start
  the pairs not played yet; delete_entry clears every set, uses() counts the pairs' slots once a job has any.

## Retail macro import: game installs, files.outside, macro_import (2026-11-25)

- Retail's install folder: HKLM\SOFTWARE\PlayOnline\InstallFolder, PlayOnlineUS\InstallFolder, PlayOnlineEU\InstallFolder
  (key table at 0x1037ca08, by region DAT_10456a28 + 4), value "0001" (0x1034f498), read with RegOpenKeyExA /
  RegQueryValueExA in FUN_101bccb0 (the gamepad tool's launcher; it runs "<value>\Tools\FFXiPadConfig.exe -game").
  The game is 32-bit, so on a 64-bit Windows the key is under Wow6432Node. Wine keeps it in the prefix's system.reg
  as `[Software\\Wow6432Node\\PlayOnlineUS\\InstallFolder]` with `"0001"="C:\\...\\FINAL FANTASY XI"`. Ours:
  installs.rs (the registry on Windows; elsewhere padreg's prefixes, a drive letter through dosdevices, c: as
  drive_c, plus the installer's default folders in each prefix).
- Mods read folders outside their own with files.outside (read only): fs.pick_folder (the system dialog; the folder
  picked is allowed), fs.open_folder (the client's question in window "__client_ask", which ui.window / update / on /
  opacity refuse; the answer is recorded before the mod's handler hears it), fs.read_outside / exists_outside /
  list_outside (full paths, resolved; under an allowed folder only; the client's mod data never), fs.game_installs.
  Allowed folders last until the mod unloads.
- actions.macro_import(folder, books): Macros::import_books saves the current set, copies the books' set files (read
  as the game reads them: a damaged file becomes an empty set, a damaged record is cleared) and their titles, leaves
  out /lua lines (macro_edit's rule), and first copies the files it replaces to USER/<id>/backup/<unix seconds>/. The
  current set is read again when its book was imported. mcr.sys is not copied (the palette stays on its book).
- Retail Macros mod (assets/mods/retail-macros): lists an install's USER/<content id> folders (the one named by
  the player's id first), the 40 books with their macro counts, and copies the picked ones with macro_import or hands
  their macros to Hotbars (mods.call "hotbar" "import_macros", per job; the book title's job, else the main job).
  Not seen live: no retail install with macros on the test machine.
- Review fixes (2026-11-27): the client's question (fs.open_folder) puts Don't Allow first and ignores every key
  while a mod pressed one that frame (Lua `synth_keys`: `input.press` / `input.send` reach the focused mod window, so
  a mod could answer for the player; a real key that frame goes too). The Lua reader checks the container's MD5 as
  `macros::read_file` does (src/md5.lua, RFC 1321's vectors in the test): a set the client would read as empty is
  damaged in the Books list too. `import_books` refuses this character's own folder (canonical paths), which only
  stripped its `/lua` lines. Hotbars' `import_entries` drops `/lua` lines itself (any mod can call it) and returns how
  many as a fourth value.

## Mods take the pad's sticks and read its button settings (ours, 2026-11-26)
- `input.take_sticks(movement, camera)` (input.capture): gamepad.rs zeroes the taken pair of `read`'s stick values
  (camera X / Y, movement X / Y) before they become the frame's stick bytes, so the character stands and the camera
  holds while a mod's own map scrolls with them. Per mod (ModState::sticks_taken, gone with the VM); pad_filter gives
  the union over running mods with the permission, nothing while no XInput pad plays.
- A taken stick also loses its slots' bits from the frame's pad word (`untaken`: 21 ..= 24 movement, 17 ..= 20
  camera). A button on a stick slot sets the slot's bit and ±127 over the axis (FUN_10005a40), and Input::axis reads
  the walk (4 / 5) and the camera (6 / 7 / 0x7c) from the bit as well as the byte, so with move right on d-pad right
  the byte alone left the character walking under the mod's map. `move_x` .. `cam_y` are from before the taking and
  keep the button's push. A movement stick switched to the d-pad (slot 25 held, or stick mode 1) is d-pad bits and
  zero movement bytes: not taken (test taken_sticks_take_their_buttons).
- `input.pad()` adds `move_x`, `move_y`, `cam_x`, `cam_y`: those stick values before the taking, as the map window's
  axes 0x79 / 0x7a / 0x7c get them, Y turned up positive as lx .. ry (padsin's default puts -lY on slot 23, so the
  game's is down positive). And `map`: the XInput buttons on slots 0 (confirm), 3 (cancel) and 1 (menu) of padsin,
  by name. A DirectInput device is not given to mods, as its buttons.

## Mod events event_start / event_end (ours, not retail; 2026-11-30)

FFXiMain 30261102_0. Two Lua events for the mods; retail has nothing like them. What follows is retail's event
lifecycle as read for them, and where ours raises each.

- The start packets' handlers are registered in FUN_10094190: 0x32 FUN_100a0200, 0x34 FUN_100a02d0, 0x33
  FUN_100a03c0 (and 0x52 FUN_100a2050). Each refuses a second event while DAT_10488ff8 is set (group 9 message 0x81)
  and anything outside game mode 0x60, then sets DAT_10488ff8 = 1, stores Mode | 0x2000 (DAT_10480cf0) and calls the
  init FUN_100aed00 (0x100a0296 / 0x100a0381 / 0x100a04d4) with EventNum, EventPara, EventNum2 and the current zone
  (S+0x3c40a). After it: DAT_1048712c = EventNum, DAT_10480cea = EventPara, DAT_10481c54 = UniqueNo, DAT_104840ca =
  ActIndex.

  | Packet | UniqueNo | ActIndex | EventNum | EventPara | Mode | EventNum2 | EventPara2 | Other |
  | --- | --- | --- | --- | --- | --- | --- | --- | --- |
  | 0x032 | @4 | @8 | @0xa | @0xc | @0xe | @0x10 | @0x12 | |
  | 0x034 | @4 | @0x28 | @0x2a | @0x2c | @0x2e | @0x30 | @0x32 | num[8] @8 -> DAT_104899b0 |
  | 0x033 | @4 | @8 | @0xa | @0xc | @0xe | (EventNum) | (0) | String[4][16] @0x10; Data[8] @0x50 -> DAT_104899b0 with Mode & 8 |

- A zone-in event comes with the 0x00A: FUN_10094190 sets DAT_10488ff8 = 1 while S+0x40e40 is not 0 (0x10095345),
  and FUN_10096640 then calls FUN_100aed00 (0x100967dd) with S+0x40e40 / +0x40e42 / +0x40e3e, Mode from S+0x40e44 as
  sent, on our own entity (DAT_10481c54 = its +0x78, DAT_104840ca = DAT_1048712a), and zeroes S+0x40e40.
- FUN_100aed00 clears DAT_104819a5 (loaded), DAT_10481672 (end asked), DAT_10481aa0 and DAT_104881e4 (cancelled)
  among the event's state. Each frame FUN_10096640 calls FUN_100aea40 (0x10096866) while DAT_10488ff8 is set and
  DAT_104819a5 is not 1, and stores its result there: 1 once the event's files are in (FUN_100aec60 / FUN_100ae350),
  FUN_100aeea0 passes and no bound entity (+0x120 bit 7) is left with its body's +0x25b clear.
- The end is asked by DAT_10481672 = 1. Alone: op 0x21 (FUN_100b34e0). With DAT_104881e4 = 1, a cancel: s2c 0x052
  mode 2 for this event (FUN_100a2050 keeps the id in DAT_10486728 and sets DAT_104840d0; FUN_10096640 takes it at
  0x10096a99 once DAT_104819a5 is set, 0x10096ad5), FUN_10124f00(0x3e, 0xf, 1, -1) while the event is loaded, allows
  it (DAT_10486c20) and has no message window (DAT_104893b8 == 0), 0x10096c79 *(inf: the cancel key; FUN_10124f00 not
  read)*, op 0x23 with DAT_104893b8 == 2 (FUN_100b2dd0: the message window was cancelled) and op 0x25 when its choice
  returns 0xff (FUN_100b2940).
- With DAT_10481672 set and DAT_10481aa0 back to 0, FUN_10096640 calls FUN_100ae960 (0x10096af4): FUN_100a0660
  builds the c2s 0x05B {UniqueNo @4 = DAT_10481c54, option @8, ActIndex @0xc = DAT_104840ca, mode @0xe = 0, EventNum
  @0x10 = DAT_1048712c, EventPara @0x12 = DAT_10480cea}; the option is 0x40000000 under DAT_104881e4, else
  DAT_104899ac. FUN_100ae3f0 runs (0x100ae972) only when FUN_100a0660 returned 1 (the packet was made): the event's
  end, which clears DAT_10488ff8 (0x100ae82b) and DAT_104819a5 (0x100ae87b).
- FUN_100ae3f0 has one other caller: FUN_10093b70 (0x10093be1), the field's teardown, while DAT_10488ff8 is set.
  FUN_10093b70 is reached through FUN_10014c90 from the main state machine FUN_10011a00's states 0xb (FUN_100149b0,
  0x10012147; it goes on to state 4, the next zone's load), 0xc (FUN_10014a20, 0x10012164) and 0xd (FUN_10014a30,
  0x100121b6, game mode 0xa0), and through FUN_10014c10 (from FUN_100013c0 and FUN_10001520, not followed) *(inf:
  0xb is the zone change and 0xd the logout; the states were not followed further)*. So an event still running when
  the field is left ends there, without FUN_100ae960: no c2s 0x05B. The next field's init (FUN_10093720, from states
  6 to 9) clears the flags again.
- Ours: `event_start(id, zone, actor)` is raised in client/event.rs `begin`, where `World::event` becomes Some: the
  point FUN_100aea40 returns 1, not the packet's arrival. `id` / `zone` / `actor` are EventPara / EventNum / UniqueNo.
  `event_end(id, zone, cancelled)` is raised at the top of `finish` (our FUN_100ae3f0); `cancelled` is the VM's flag
  (as DAT_104881e4: the 0x05B's option 0x40000000), and true for our idle ending (every thread ended without op
  0x21: we send the 0x05B with 0x40000000 after the server's release or 10 s; retail has no such ending).
- A zone change: ours drops the event when the next zone's 0x00A comes (`event::drop_on_zone`), not at the teardown,
  and without `finish`; `event_end` is raised there with cancelled = true (ours: retail's cancel flag is not set by
  the teardown). At logout Host::stop gives the mods the `event_end` before `logout`. Not changed here: ours holds
  the event from the 0x00B to the 0x00A (game.event() stays non-nil until then) and the zone-in resets what it needs
  itself, where retail runs FUN_100ae3f0 before the next zone loads.
- An event that never loads raises neither: one a zone change drops while it waits for its actors, and one whose
  zone file has no script (ours answers that with a 0x05B at once).
- Test: client::lua::tests::event_start_and_end_reach_the_mods.
- Seen in game (the user, 2026-12-01, with Mod Dev Utils' /evlog; each id, zone and actor is the one in the client's
  own "event start:" line): a plain talk (zone 257 event 0x22d, cancelled = false); an event with parameters and
  menus (0x21fc, a home point: Escape on the menu gives cancelled = true, an option cancelled = false, and a warp
  gives event_end before zone_change, the script having ended first); a zone-in event (zone 280 event 0x3e8: actor
  is our own id and event_start comes after zone_change); a reload of the mod during an event (no second
  event_start, one event_end). Not seen: a cancel by s2c 0x052 mode 2, the idle ending, a zone change that drops a
  running event, and Host::stop with an event running (the user's /logout and /shutdown during an event did not log
  out).

## The macro gate for mods: game.info().macros (2026-11-15)

<!-- dll-build: 30261102_0 -->

Symptom: a mod that runs macros from the pad (Hotbars' crossbars) can't tell when retail would refuse a macro. With RT
held at a `<stpc>` target prompt, A runs the slot again instead of confirming the target.

- FUN_101a33e0 (30261102_0 FUN_101a49b0, asm 0x101a49b0..0x101a4ac5) closes the macro keys and the palettes when any
  of these holds: not in the field (scene state != 0x60); FUN_1015dce0 (cinema mode, rem4line +0x48, or the UI
  hidden); the target prompt (+0x59); the party cursor (+0xc4); the myroom object's mode (DAT_106631d4 +0x1c) != 0;
  FUN_10087070(0) (an event, frozen, charmed, fishing / digging); own +0x170 2 / 3. Then a focused window
  (FUN_1015edb0, or DAT_1057876c +0x68) closes it unless it is playermo, a palette or mp_pmode.
- Ours tested `event::active` in place of FUN_10087070(0), and not the myroom mode. It now uses `textcmd::busy` and
  `layout` / `garden` (myroom modes 1 and 4 / 2 and 3). +0x68 is still unidentified.
- `game.info().macros` returns the gate without ours' "macro book loaded" test, which retail doesn't have.

## The macro gate inside mod calls sees mod windows (2026-11-16)

- `game.info().macros` (and `menu_open`) count a mod window with the keys as a focused window (FUN_101a33e0's
  focus test). But every mod call moves the host out of the World first (`std::mem::take(&mut w.lua)`), so the
  World read from inside a pad / key filter or the mod phase held an empty host, and a focused mod window never shut
  the gate there. A crossbar mod's filter then fired slots while another window (its manager) had the keys.
- `Host::park` now moves the host out and leaves a stand-in that shares the mods' states (`Rc<RefCell<ModState>>`),
  `/lua hide` and the frame info, so every World-side query during the call (focused, typing, modal, the help bar,
  the edge panels) reads the mods as they are at that moment: a window closed, a mod hidden or unloaded (its state's
  `gone`) in the same call shows at once. A state its mod's code holds right then is passed over (`try_borrow`).
- `ui.native.menu_open()` now also counts a mod window with the keys inside mod calls (docs updated): map-overlay's
  Escape leaves the overlay open while such a window has the keys, as it does for the game's windows.
- `hud.image` (and `hud.set` on an image) takes a game sprite in place of a PNG: `game` (a sprite library of the
  in-game menus by name, e.g. "menu    keytops3") with `index` (`hud::load_game`, `GameUi::sprite_rgba`). Ours, not
  retail: the pixels come from the menu file the client has loaded from the player's game files, so a mod can draw the
  game's own art (the map's point markers, say) without carrying a copy. The texture is keyed by library, index and
  the pixels' hash (`hud::game_key`), shared by every mod: a sprite whose cells use a window style's texture is other
  pixels after `GameUi::set_style`, and the older texture goes stale as a changed PNG's does (`GameUi::image`;
  `hud_game_sprite_key_has_its_pixels`). It needs the game's UI data, which mods have from load on but only in the mod
  phase (`api::GuRef`, lent in `lua::frame`): in a filter, a packet hook or an input filter it raises, as
  `res.status_info` and `game.map` do; the errors are tested (`hud_image_names_its_picture_one_way`), a sprite drawn
  this way has not been seen in game yet.
