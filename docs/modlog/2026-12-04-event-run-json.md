## event-run prints what was said as JSON (ours, 2026-12-04)

A tool of ours; retail has nothing like it.

- `vana-client event-run <zone> <event> --json` runs the event headless as before and prints, a JSON object a
  line, each message (`id`, `op`, `speaker_id`, `speaker`, `text`), each choice (`id`, `question`, `options`,
  `cursor`) and then `{"kind": "end", "finished", "frames"}`.
- `speaker` is the name shown before the line when it was said: the zone list's name (the file `npc_names` reads),
  or the one op 0xb5 sub 0 has given the actor since, an empty one being the list's again, as the client's host
  does it. `text` is the message without that name, as a mod's `message` event has it (`font::plain`).
- Each message also has `template` (null when the line has nothing to fill in) and `fills` (`kind`, `text`), the
  same as that event's (MODLOG "Mod events message / message_end"), from the same code: `Effect::Message` carries
  both. Unit test: the same one (a line with nothing filled in has a null `template` and no `fills`).
- `--player <name>` and `--female` set what the text codes for the player's name and sex give. The sex is one
  thing, as in the client (client/event.rs `female` and `male`, both from the race): a female `--race` (2, 4, 6,
  7) is female without `--female`, and `--female` with a male race is refused. Unit test:
  `event_vm::tests::scripted_player_sex_agrees`.
- `--json` fails when the zone's name list cannot be read, rather than naming speakers by index.
- Checked by unit test (`event_vm::tests::said_json_names_the_speaker_as_shown`) and by hand on this install's
  files: Windurst Waters event 30035 gives "???" for both of entity 0x010ee1e9's lines (its block's entry 10 names
  it so; the zone list has "Iroha"), and Mhaura event 50 with parameter 8 = 1 gives "...procure some mandragora
  dewdrops from mandragoras...", the item being a number the event sets itself.
