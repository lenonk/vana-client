## Chat: a typed accented letter goes out as retail's pair, not '?' (2026-12-03)

- The gap: `encode_sjis` writes '?' for a character Shift-JIS lacks, so a typed "café" was sent as "caf?".
- Retail (FFXiMain 30261102_0 and the US PlayOnline's polcore.dll / app.dll beside it): the window is an ANSI one
  (FUN_100165b0), so a key arrives as one WM_CHAR byte (FUN_100016c0 -> FUN_10007860 -> FUN_101b4cc0, which
  refuses only control codes, FUN_1011e720). FUN_101b7de0 hands that byte to the host (FUN_10312984, slot +0x11b0
  of the table at DAT_10457bdc: polcore 0x10029700 -> 0x10029540) and inserts every byte it gets back into the
  chat line (FUN_101b61f0). For a byte from 0x80 up, with polcore's flag at 0x100ff500 set, the host writes 0x85
  and then the byte less 0x40 (0xBF gives 0x80) or, from 0xC0, less 0x21. app.dll sets the flag (0x1029dfd4) to
  "its region is not 0", and the region indexes its table `SOFTWARE\PlayOnline`, `SOFTWARE\PlayOnlineUS`,
  `SOFTWARE\PlayOnlineEU`: so the US and European PlayOnline convert and the Japanese one does not (there the
  byte gives nothing, or a kana for 0xA1..0xDF). The game's language (DAT_10457bd8 +8) is not asked. The filter
  before sending (FUN_10191100, from /say FUN_10078260 and /tell FUN_10078600) keeps a pair whose first byte is a
  lead byte (FUN_1011eec0: 0x85 is one), and the senders (FUN_100e3400, FUN_100e3570) copy the text as it is.
  Typing never makes row 88, the row the English files write the same letters in.
- Ours, first version: `font::typed_latin` is that conversion from the character's Windows-1252 byte, and
  `chat_bytes` (client/net.rs, the text of c2s 0x0B5 and 0x0B6 only) used it where `encode_sjis` gave '?', unless
  the client's language is Japanese. A character Shift-JIS has (the degree sign, the multiplication sign) keeps
  its Shift-JIS bytes as before, where a US retail client would type the row 85 pair: both are bytes retail sends.
  Windows-1252's five empty bytes are not sent.
- The pair at the key (review of #422). Made only in `chat_bytes`, the pair was on the wire and nowhere
  else: the line being typed and our own echo went through `encode_sjis` to the game's font as "caf?" while
  others read "café", and `fep::lengths` counted the letter as one byte of the line's 120 where it goes out as
  two. Retail has none of that because FUN_101b7de0 makes the pair before the line holds anything: it refuses
  the key when the line's length plus the converted length passes the line's room (param_1[0x3c46]), then
  inserts the converted bytes (FUN_101b61f0).
  - Ours now: `fep::insert`, where text enters the chat line, runs it through `font::typed_char`: the letter
    becomes the PAIR_BASE char of its pair (not for a Japanese client). The line as drawn, its length, the
    echo, the line history and the packet all hold the pair.
  - So anything typed in the chat line carries the pair, a command's text too, as retail's line does. The fields
    outside the chat line (macros, comments, search) are still as they were.
  - `chat_bytes` keeps the conversion, and that part is ours, not retail's: text that never passed the line (a
    macro's line, a mod's `/say`) would otherwise go out with '?'.
  - Ours, for what is not the game's: a mod (its commands, the typed-line filters, `chat.line`) and the
    clipboard get the letter, not the pair (`font::latin_text`); a line a mod puts into the chat line, or a
    filter gives back, is taken as typed.
- Pasted text, read 2026-12-04: FFXiMain has no paste. It does not import GetClipboardData and the name is not in
  the file for a lookup at run time; its two clipboard users, FUN_10001cc0 (CF_TEXT) and FUN_10001d20
  (CF_UNICODETEXT), only write. So our Ctrl+V is ours, and so is giving pasted text (and an IME's result) the
  typed conversion. Unread, and the code would answer it: whether the host's table offers a clipboard read
  (polcore.dll's imports; that file is not on the machine this was read on).
- **Not validated against the European PlayOnline's polcore.dll / app.dll**, which this install does not have:
  everything above is the US copies' (the US and Japanese polcore here are the same in this function). That a
  German or French install sends the same pairs is expected, not proven. Also not read: macro text; the other
  callers of FUN_100e3400 than /say; retail's own fields outside chat, which accept such a pair only in one kind
  of field (FUN_101b8320), not followed further; that Windows hands the key over as a Windows-1252 byte is
  Windows' doing, not in the game's code.
- Tests: dat::font::tests::typed_latin_pairs, typed_text_is_the_pair, client::net::tests::chat_typed_latin. The
  pair at the key is not seen in game yet.
