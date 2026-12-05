## Mod events message / message_end (ours, 2026-12-01)
Nothing of retail's is claimed: the game has no mods. For a mod that speaks each line of dialogue, which
`game.event()` could not serve: it gives one page at a time, wrapped to the log's width, the name on the first page
only, and neither the line's id nor its speaker.
- `message(info)` is raised where a message opens, with `info` a table: `serial` (ours, counted from 1), `id`,
  `zone`, `event`, `speaker`, `speaker_id`, `text`, `waiting`, `kind`. `message_end(info, how)` is raised where it
  goes.
- An event's message: in `LiveHost`'s `Effect::Message` (`client/event.rs`). The VM (`event_vm.rs` `message`) puts
  "{name} : " before the text whenever it has a speaker; the handler takes the same name off again
  (`Host::name`) so the mods get name and text apart, and the speaker's entity id through `wid`. Ends: the timed
  close and the script's auto-advance in `update` ("timed"), Enter on the last page and the cancel key in `key`
  ("confirm", "cancel"), `finish` and `drop_on_zone` with one up ("event_end", before the mods' `event_end`).
- With the message queue (MODLOG "Event messages queue: lines said back to back are all shown"): a line made while another is up waits behind it, so
  `message` is raised when a line shows, not when the script makes it. The message carries what `message` will
  say (`Msg::untold`) and `tell_shown` raises it as the message takes the window: at once in `Effect::Message`
  when nothing is up, else in `close_msg` as the one before it closes. No message takes another's window, so
  `message_end` has no "replaced". A message that outlives its event (`finish`, no page logged) keeps what it was
  told, or is told of from `loose_step` when it takes the window, so its `message` and `message_end` can come
  after `event_end`. A cancel takes the open message and those waiting: the open one ends with "cancel", the
  waiting ones were never told of. No unit test covers the mod events' order with a queue.
- A line the server sends (`zone_text`: s2c 0x036 / 0x02A / 0x027 / 0x03B): raised once the text is expanded and
  the "%s : " prefix is known, with the prefix as `speaker` and the packet's UniqueNo as `speaker_id`. A 0x03B line
  ends as it leaves `loose_msgs` (`loose_step` "timed", `loose_key` "confirm", `cancel_queues` "event_end"); a log
  line (the other three packets) has no window and ends at once ("timed").
- The text is `font::plain` of the expanded line, every page, lines apart by '\n'. `kind` is "system" for no name,
  else "npc" for a sent line and "event" for the script's.
- `actions.advance()` still does nothing for a waiting 0x03B line outside an event (`event::active`): not changed
  here.
- `template` and `fills` (ours): `dialog::expand` records each stretch a code fills in (`Expanded::fills`: the
  player's name, code 08; a number, codes 0a and 12 and the count of grammar kinds 03 / 04; an item, grammar kinds
  20..2a; a key item, kinds 30..36 and 42..45, each with the article the block puts before it), and
  `Expanded::template` replaces them with `<player>`, `<number>`, `<item>`, `<key item>`. The other names a block
  fills in (places, titles, weather, objectives, spells) stay as text.
  An item slot left empty still has its token. Unit tests `template_names_what_was_filled_in` and
  `template_of_an_item_line`.
- Unit test `message_and_its_end_reach_the_mods` (the table as a handler gets it).
- Seen in game: a mod that plays a recorded line for each message runs on these events (`message` starts a
  line, `message_end` and its `how` end it, `template` finds a line whose text was filled in), played through
  the cutscenes of Rhapsodies of Vana'diel chapter 1 on a local LandSandBoat server.

