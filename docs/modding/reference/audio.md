# `audio`

`audio` plays sounds: WAV files in your mod's folder, the game's sound effects and interface sounds,
and it can take over the background music (hold a track of your choice, or silence it). No permission is needed.
Every call is queued and the sound starts after the mod phase (in the lobby a call raises `not available in the lobby (before login)`); nothing plays without an audio device (a file's sound then ends as `failed`, on the frame it was asked for). Sounds play at the player's effects volume, so
a `volume` of 1 is as loud as the game's effects, and a sound that is playing follows that setting when the player
changes it. A cutscene that turns the world's sounds down does not turn a file's sound down. A mod's hold on the music ends when it gives it back or unloads.

A file's sound has a handle: [`audio.play`](#audioplay) returns it, and with it you can stop the sound, change its
volume, and ask whether it still plays. Several of your sounds can play at once. A game effect
([`audio.play_se`](#audioplay_se), [`audio.play_ui`](#audioplay_ui)) has no handle, and is skipped when the game is
already playing as many sounds at once as it allows; a file's sound is not skipped then, but takes the place of the
oldest effect that may give way, and the game's effects do not take a file's sound's place in turn (a looping
ambient sound of the game's can, with nothing else left to give way; the file's sound then ends as `taken`).

Mods' sounds count against the player's limit on sounds at once (Sound Effect Channels in the sound settings, 12
by default). All mods together may hold half of it, six at the default, and one where half would be none. One more
than that takes the place of the oldest mod sound still playing, yours or another mod's, which ends as `taken`. The
limit moves: the game raises it to 20 for some events, so the share is 10 until the event ends, and the player can
change the setting. When it drops, the oldest mod sounds past the new share end as `taken` too. What the mods do not
hold is left to the game's effects; with the setting at 1 that is nothing, and the game's effects wait while a mod's
sound plays. If you keep many sounds going at once (loops of an ambience, say), expect the oldest to go, and listen
for `sound_end`. A sound the mixer has no voice for at all ends as `failed`. When a file's sound ends,
however it ends, the [`sound_end`](events.md#sound_end) event says so. A mod's sounds stop when the mod unloads
(a reload too), and every mod's sounds stop at logout, with no event then.

```lua
-- A chime from the mod's folder when we gain a status effect.
events.on("buff_gain", function(id)
  audio.play("sounds/chime.wav", 0.8)
end)
```

## Functions

| Function | What it does |
| --- | --- |
| [`audio.play(path, volume?)`](#audioplay) | Plays a sound file from the mod's folder, and returns its handle. |
| [`audio.playing(handle)`](#audioplaying) | Whether a sound you started still plays. |
| [`audio.stop(handle)`](#audiostop) | Stops a sound you started. |
| [`audio.volume(handle, volume)`](#audiovolume) | Changes the volume of a sound you started. |
| [`audio.play_se(id, volume?)`](#audioplay_se) | Plays one of the game's sound effects by id. |
| [`audio.play_ui(id)`](#audioplay_ui) | Plays one of the game's interface sounds by id. |
| [`audio.music(id?)`](#audiomusic) | Holds the music on a game track, or gives the music back. |
| [`audio.mute_music(on?)`](#audiomute_music) | Silences the music, or gives it back. |
| [`audio.music_slots()`](#audiomusic_slots) | The zone's music tracks, as the server set them. |

## `audio.play`

```lua
audio.play(path, volume?) -> integer
```

Plays a sound file from your mod's folder once. The file is a 16-bit PCM WAV (mono or stereo, any sample rate) or a
game sound file in the SeWave format.

**Parameters**

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `path` | `string` | yes | The file, relative to the mod's folder (e.g. `"sounds/ding.wav"`). |
| `volume` | `number` | no, default `1` | 0..1 (clamped), scaled by the player's effects volume. |

**Returns** `integer`: the sound's handle, for [`audio.playing`](#audioplaying), [`audio.stop`](#audiostop) and
[`audio.volume`](#audiovolume). It is yours alone: another mod cannot use it.

**Errors**
- `<path>: outside the mod's folder` when `path` contains `..` or `:`, or starts with `/`.
- `<path>: <reason>` when the file cannot be read (for example, it does not exist).
- `<path>: <reason> (16-bit PCM WAV, mono or stereo)` when the file is not a sound the client can play
  (for example an 8-bit or 24-bit WAV).
- `bundled mods carry no sound files` for a mod that ships inside the client.

**Example**

```lua
-- /ding plays the mod's ding.wav at half volume.
commands.register("ding", function()
  audio.play("ding.wav", 0.5)
end)
```

The file is read and checked when you call `audio.play`, so a missing or wrong file raises its error right there;
the sound itself starts after the mod phase.

## `audio.playing`

```lua
audio.playing(handle) -> boolean
```

Whether a sound you started with [`audio.play`](#audioplay) still plays. It is true from the call that started it
(though the sound itself begins after the mod phase) until the sound has run out or been stopped.

**Parameters**

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `handle` | `integer` | yes | What `audio.play` returned. |

**Returns** `boolean`: false too for a handle that is not yours. A sound the client could not start (there is no
audio device) counts as playing until the frame's end, when it ends as `failed`.

**Example**

```lua
-- Say a line, and print when it has finished.
local line = audio.play("lines/hello.wav")
wait_until(function() return not audio.playing(line) end)
print("said")
```

## `audio.stop`

```lua
audio.stop(handle) -> nothing
```

Stops a sound you started, at once. Nothing happens for a sound that has ended, or a handle that is not yours.

**Parameters**

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `handle` | `integer` | yes | What `audio.play` returned. |

**Returns** nothing.

**Example**

```lua
-- One line at a time: a new line cuts the one before.
local line
local function say(path)
  if line then audio.stop(line) end
  line = audio.play(path)
end
```

## `audio.volume`

```lua
audio.volume(handle, volume) -> nothing
```

Changes the volume of a sound you started, while it plays.

**Parameters**

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `handle` | `integer` | yes | What `audio.play` returned. |
| `volume` | `number` | yes | 0..1 (clamped), scaled by the player's effects volume. |

**Returns** nothing.

**Example**

```lua
-- Follow a volume setting while a long sound plays.
events.on("settings_changed", function(key, value)
  if key == "volume" and music then audio.volume(music, value / 100) end
end)
```

## `audio.play_se`

```lua
audio.play_se(id, volume?) -> nothing
```

Plays one of the game's sound effects by its id, without a position in the world.

**Parameters**

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `integer` | yes | The game's sound effect id. |
| `volume` | `number` | no, default `1` | 0..1 (clamped), scaled by the player's effects volume. |

**Returns** nothing.

**Example**

```lua
-- Play effect 100 at full volume, then again quieter.
commands.register("se", function()
  audio.play_se(100)
  sleep(1)
  audio.play_se(100, 0.3)
end)
```

## `audio.play_ui`

```lua
audio.play_ui(id) -> nothing
```

Plays one of the game's interface sounds by id: the sounds its menus make for a cursor move, a selection, a
cancel and so on. Use it so a mod's windows and prompts sound like the game's.

**Parameters**

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `integer` | yes | The interface sound's id. |

**Returns** nothing.

**Example**

```lua
-- An interface sound when the mod's window opens.
commands.register("panel", function()
  ui.open("panel")
  audio.play_ui(13)
end)
```

Interface sounds play at the game's interface level; there is no volume parameter.

## `audio.music`

```lua
audio.music(id?) -> nothing
```

Holds the background music on one of the game's tracks by id: while your mod holds it, the game stops choosing the
music itself (field, battle, night and the like). Called with no id, it gives the music back and the track the
situation calls for plays again.

**Parameters**

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `integer` | no, default `nil` | The game's music track id; `nil` gives the music back. |

**Returns** nothing.

**Example**

```lua
-- /theme holds track 101 for a minute, then gives the music back.
commands.register("theme", function()
  audio.music(101)
  sleep(60)
  audio.music()
end)
```

Only one mod holds the music at a time: a newer `audio.music(id)` or `audio.mute_music()` from any mod takes it over.
Giving it back (`audio.music()` or `audio.mute_music(false)`) only counts from the mod that holds it. The hold also
ends when the mod unloads.

## `audio.mute_music`

```lua
audio.mute_music(on?) -> nothing
```

Silences the background music (it fades out) and keeps it silent while your mod holds it, or gives the music back.

**Parameters**

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `on` | `boolean` | no, default `true` | `true` silences the music; `false` gives it back. |

**Returns** nothing.

**Example**

```lua
-- No music while an event (a cutscene) is under way.
local muted = false
events.on("frame", function()
  local busy = game.event() ~= nil
  if busy ~= muted then
    muted = busy
    audio.mute_music(busy)
  end
end)
```

`audio.mute_music(false)` and `audio.music()` do the same thing: they release your mod's hold on the music, whether
it held a track or silence.

## `audio.music_slots`

```lua
audio.music_slots() -> integer[]
```

The zone's music tracks as the server set them, in the game's eight slots: 1 day, 2 night, 3 solo battle, 4 party
battle, 5 mounted, 6 K.O., 7 and 8 set by events. 0 is an unset slot. The game picks one by our state and the hour
(night from 18:00 to 6:00); `audio.music` can play any of them.

**Returns** `integer[]`: eight track ids.

**Errors** "game state is not available here" in the lobby.

**Example**

```lua
-- The zone's field music while fighting.
events.on("status_change", function(status)
  local slots = audio.music_slots()
  if status == 1 then audio.music(slots[1]) else audio.music() end
end)
```
