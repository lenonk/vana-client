## Text for mods and the modern faces: the font's Latin rows as letters (ours, 2026-12-03)

- The gap: the game writes its accented letters as two-byte codes in rows Shift-JIS leaves empty. `decode_sjis`
  keeps such a pair as a private-use character so the game's font is given the same bytes, and `plain` /
  `plain_char` (dat/font.rs), which make the text a mod gets (`game.event()`'s lines and menus, names) and the text
  the modern interface's faces draw, turned only the apostrophe (85 52), German's marks (85 44 / 85 53) and the
  curly quotes (87 B2 / 87 B3) into Unicode and dropped the rest: "fiancée" (`66 69 61 6e 63 88 69 65`) came out
  as "fiance", and every German and French accented letter went the same way.
- Retail has no table for this: it draws a pair by its glyph index (FUN_10119620, our `sjis_index`) and never
  turns text into another encoding. `plain` is ours, so the mapping is read from the font: `text-shot` renders of
  rows 85 and 88 (every cell, the compressed atlas; the ja, en, de and fr atlases give the same picture). The font
  holds Windows-1252's upper half twice:
  - 85 40..7E are 0x80..0xBE and 85 80 is 0xBF (the euro, the low and curly quotes, the dashes, œ, «, », °, the
    no-break space at 85 60, ¿). The cells of 0x81, 0x8D, 0x8F, 0x90 and 0x9D are boxes.
  - 85 9F..DE are 0xC0..0xFF (À to ÿ).
  - 88 40..7E are 0xC0..0xFE again and 88 80 is 0xFF.
  - 85 81..9E are half-width katakana (｣ to ﾀ by the look of them) and 85 DF.. / 88 81.. are blank cells, then the
    font's next cells; no text uses any of them and they stay dropped.
- What the install's text uses (every zone dialogue file of the four languages, 1,264 files, parameter codes
  skipped; entries holding the pair). English writes row 88: é 88 69 (103), ñ 88 71 (14), ç 88 67 (2), à 88 60, ä
  88 64, è 88 68 and the dash 85 57 (1 each). German and French write row 85: ü 85 DB (1,922,936 German), ä 85 C3
  (1,243,170), ö 85 D5 (126,218), ß 85 BE (67,214), Ä Ö Ü 85 A3 / B5 / BB, the marks 85 44 / 85 53 (191,735); é
  85 C8 (1,928,876 French), à 85 BF (1,256,820), ê 85 C9 (1,102,623), â 85 C1, è 85 C7, î 85 CD, ï 85 CE, ç 85 C6,
  ô 85 D3, ù 85 D8, û 85 DA, ë 85 CA, æ 85 C5, Â 85 A1, Ç 85 A6, É 85 A8, Ô 85 B3, œ 85 5C, Œ 85 4C, the
  no-break space 85 60 (2,571), « » 85 6B / 85 7B, ° 85 70, and in a few lines … ‚ ‘ ’ ” – ‹ › § × ÷ † ´. Each of
  those was also read in a word of the text ("Beschützen", "tête", "Großschwert"). The d_msg and XISTRING string
  tables were scanned roughly (runs of text, not parsed): the same row 85 letters in German and French, nothing
  new.
- The change: `latin_pair` in dat/font.rs gives the Windows-1252 character of a cell and `plain_char` asks it for
  rows 85 and 88, so the three marks it listed before come from the same rule and give what they gave. The bytes,
  `decode_sjis`, `encode_sjis` and the game font's path are as they were. `german_quotes_str`'s comment no longer
  says the marks' glyphs are unchecked.
- Shows in: the text mods read, and the modern interface in German and French (chat, game text, area names), which
  drew those lines without their accented letters.
- The game's second music note (81 ED, a note in the font, in no dialogue file) stays dropped.
- Test: dat::font::tests::latin_pairs_plain. Not seen in game.
