## Mod sounds: handles (ours, 2026-12-01)
Nothing of retail's: the game has no mods. For a mod that speaks NPC lines (it must stop a line and know when one
has ended).
- `audio.play` returns a handle that counts up from 1 over every mod and is never given twice;
  `audio.playing`, `audio.stop` and `audio.volume` take it, and a mod reaches only its own. The mixer knows the
  sound by another handle, from `audio::MOD_HANDLES` (0x4d4f0000..0x4d500000, clear of the game's voice handles):
  those are 65,536 and go round, passing over any still in use, so the mod's handle is kept apart from them (the
  first version gave the mixer's to the mod, and one kept for an hour could come to name another mod's sound). A
  mod sound goes to the mixer as `Cmd::PlaySe` under its mixer handle with the effects limit as its steal limit, so
  at a full table it takes the oldest voice that may give way (as `play_voice` does) rather than being refused, as
  the handle-less call was.
- `audio.playing` reads the host's table of the mods' sounds (`lua::audio::Playing`, one `Rc` for the host and
  every mod's VM). A sound is in it from the `audio.play` call; the app marks it once it has given it to the mixer
  (`lua::audio::frame`, after the mod phase), and from then on it is dropped on the first frame the mixer's alive
  list (voices on their way included) no longer has it. No frame count is kept, so a logout changes nothing for a
  lobby mod's handles, and no world is needed, so `audio.play` works where none is lent (a chat filter). The first
  version kept the list on the World and asked the world for it, which failed in both places.
- A mod's sounds stop when it unloads (`lua::audio::unloaded`: a stop for each the mixer has, and the requests
  still on their way are skipped), and every mod's at logout (`lua::audio::logout`, a lobby mod's too). Without
  it a sound played on with nothing able to reach it: a looping SeWave file for good, and through the lobby.
- A mod sound plays at `audio::MOD_PRIORITY` (10000: above the game's effects at 0, below the kept ambient loops
  at 20000), so on a full table a new game effect takes another effect's voice and never a mod's sound; only
  another mod sound can take it (mixer test `effects_do_not_take_a_mod_sound`).
- The `sound_end(handle, how)` event: each frame the handles that have left the list are raised with how they
  ended: "stopped" (a mod's `audio.stop` was handed over), "taken" (the mixer publishes the handles of stolen
  voices in `Status::stolen` before the alive list loses them, holding that list back a mix when it cannot, and
  the app reads the alive list first and the stolen handles second), else "finished"; "failed" at once when the bytes
  could not be decoded, or when there is no mixer to give them to (no audio device, or sound off: the queue is
  emptied all the same). Raised to every mod.
