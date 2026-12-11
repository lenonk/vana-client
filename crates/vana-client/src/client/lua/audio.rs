//! Sound for mods (docs/lua-mods.md 4.14): the mod's WAV (or SeWave) files and the game's effects
//! through our mixer, at the effects volume. A file's sound has a handle, to stop it, set its volume and ask
//! whether it still plays. All of it is ours: retail has no mods.

use mlua::{Lua, Table};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// A mod's hold on the music: a game track by id, or silence.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::client) enum Music {
    Track(u32),
    Mute,
}

/// A sound a mod asked for, played by the app after the mod phase.
pub(in crate::client) enum Sound {
    /// File bytes (a WAV or SeWave file, its header checked), a level 0..127 and the mixer's handle for the
    /// sound.
    File(Arc<[u8]>, i32, u32),
    /// Stop the sound of a mixer handle.
    Stop(u32),
    /// A mixer handle's level 0..127.
    Level(u32, i32),
    /// A game effect by id and level.
    Se(u32, i32),
    /// An interface sound by id.
    Ui(u32),
}

fn level(volume: Option<f32>) -> i32 {
    (volume.unwrap_or(1.0).clamp(0.0, 1.0) * 127.0).round() as i32
}

/// One sound a mod started with audio.play.
struct Voice {
    /// The handle its mod has for it.
    id: u64,
    /// The mod's id.
    owner: String,
    /// The app has given it to the mixer. Until then it is on its way there in a queue, and is not looked for in
    /// the mixer's list.
    sent: bool,
    /// Why it ends, once that is known: "stopped" (its mod's audio.stop) or "taken" (the mixer gave its voice to
    /// another sound). A sound that leaves the list with neither has run out.
    why: Option<&'static str>,
}

/// The mods' sounds (audio.play handles) from the call that asks for one until the mixer has dropped it. One for
/// the host and every mod's VM (`Shared`), so a mod reads it wherever its code runs (a chat filter has no world
/// lent), and it lasts as long as the host does: a lobby mod's handles stay true through a logout.
#[derive(Default)]
pub struct Playing {
    /// By the mixer's handle for the sound (one of MOD_HANDLES).
    voices: HashMap<u32, Voice>,
    /// The mods' handles of those sounds: each to the mixer's.
    ids: HashMap<u64, u32>,
    /// The last handle given to a mod. They count up and are never given twice, so a handle a mod has kept names
    /// its sound or nothing: the mixer's handles are few and are used again.
    last_id: u64,
    /// Where the search for a free mixer handle starts, as an offset into MOD_HANDLES.
    next_voice: u32,
}

pub(super) type Shared = Rc<RefCell<Playing>>;

impl Playing {
    /// A sound `owner` asks for: the mod's handle and the mixer's, which no sound here has now. None with every
    /// mixer handle in use.
    fn ask(&mut self, owner: &str) -> Option<(u64, u32)> {
        let r = crate::audio::MOD_HANDLES;
        let n = r.end - r.start;
        let voice = (0..n).map(|k| r.start + (self.next_voice + k) % n).find(|h| !self.voices.contains_key(h))?;
        self.next_voice = (voice - r.start + 1) % n;
        self.last_id += 1;
        self.voices.insert(voice, Voice { id: self.last_id, owner: owner.to_string(), sent: false, why: None });
        self.ids.insert(self.last_id, voice);
        Some((self.last_id, voice))
    }

    /// The mixer's handle of `owner`'s sound `id` while it still plays (one its mod stopped no longer does).
    fn voice(&self, owner: &str, id: u64) -> Option<u32> {
        let voice = *self.ids.get(&id)?;
        let v = &self.voices[&voice];
        (v.owner == owner && v.why != Some("stopped")).then_some(voice)
    }

    /// `owner` stops its sound: the mixer's handle, when there was one to stop.
    fn stop(&mut self, owner: &str, id: u64) -> Option<u32> {
        let voice = self.voice(owner, id)?;
        self.voices.get_mut(&voice)?.why = Some("stopped");
        Some(voice)
    }

    /// Forgets a sound: the mod's handle it had.
    fn remove(&mut self, voice: u32) -> Option<u64> {
        let v = self.voices.remove(&voice)?;
        self.ids.remove(&v.id);
        Some(v.id)
    }

    /// The app gave the sound to the mixer.
    fn sent(&mut self, handle: u32) {
        if let Some(v) = self.voices.get_mut(&handle) {
            v.sent = true;
        }
    }

    /// The mixer gave the sound's voice to another.
    fn taken(&mut self, handle: u32) {
        if let Some(v) = self.voices.get_mut(&handle) {
            v.why.get_or_insert("taken");
        }
    }

    /// A mod has gone: its sounds the mixer has, for the app to stop (they end as stopped). Those still on their
    /// way are forgotten, and their requests with them.
    fn gone(&mut self, owner: &str) -> Vec<u32> {
        let mut mine: Vec<u32> = self.voices.iter().filter(|(_, v)| v.owner == owner).map(|(&h, _)| h).collect();
        mine.sort_unstable();
        mine.retain(|&h| {
            let v = self.voices.get_mut(&h).unwrap();
            v.why = Some("stopped");
            v.sent || self.remove(h).is_none()
        });
        mine
    }

    /// The mixer's list of the sounds still playing, taken once a frame: the sounds given to it that have left the
    /// list, each by its mod's handle with how it ended ("stopped", "taken" or "finished"), oldest first. They are
    /// forgotten here.
    fn listed(&mut self, now: &std::collections::HashSet<u32>) -> Vec<(u64, &'static str)> {
        let gone: Vec<u32> = self.voices.iter().filter(|(h, v)| v.sent && !now.contains(h)).map(|(&h, _)| h).collect();
        let mut ended: Vec<(u64, &'static str)> = gone
            .into_iter()
            .filter_map(|h| self.voices.get(&h).map(|v| v.why.unwrap_or("finished")).zip(self.remove(h)))
            .map(|(how, id)| (id, how))
            .collect();
        ended.sort_unstable();
        ended
    }
}

/// A mod is unloaded: its sounds stop with it. A sound has nothing else to end it once its mod cannot reach it,
/// and a looping file never ends.
pub(super) fn unloaded(host: &mut super::Host, owner: &str) {
    let mine = host.playing.borrow_mut().gone(owner);
    host.sounds.extend(mine.into_iter().map(Sound::Stop));
}

/// Logout: every mod's sound stops, a lobby mod's too, and what was asked for and not yet played is dropped. No
/// `sound_end` follows: the events of the world end here.
pub(in crate::client) fn logout(host: &mut super::Host, a: Option<&mut crate::audio::Audio>) {
    let voices = std::mem::take(&mut host.playing.borrow_mut().voices);
    host.playing.borrow_mut().ids.clear();
    host.sounds.clear();
    if let Some(a) = a {
        for (handle, v) in voices {
            if v.sent {
                a.voice_stop(handle, 0);
            }
        }
    }
}

/// The mods' sounds for this frame, after the mod phase: what they asked for goes to the mixer, and each sound that
/// has ended since the last frame is the mods' `sound_end` (ours). With no mixer (no audio device, or sound off)
/// a file's sound fails and the rest is dropped, so nothing waits on a sound that will never play.
pub(in crate::client) fn frame(host: &mut super::Host, mut a: Option<&mut crate::audio::Audio>) {
    let playing = host.playing.clone();
    let mut playing = playing.borrow_mut();
    for s in std::mem::take(&mut host.sounds) {
        match (s, a.as_deref_mut()) {
            // Its mod was unloaded before the request came.
            (Sound::File(_, _, handle), _) if !playing.voices.contains_key(&handle) => {}
            (Sound::File(bytes, level, handle), a) => {
                if a.is_some_and(|a| a.play_bytes(handle, bytes, level)) {
                    playing.sent(handle);
                } else if let Some(id) = playing.remove(handle) {
                    host.raise("sound_end", vec![id.into(), "failed".into()]);
                }
            }
            (_, None) => {}
            (Sound::Stop(handle), Some(a)) => a.voice_stop(handle, 0),
            (Sound::Level(handle, level), Some(a)) => a.mod_level(handle, level),
            (Sound::Se(id, level), Some(a)) => a.play_se(id, level),
            (Sound::Ui(id), Some(a)) => a.play_ui_se(id),
        }
    }
    // A voice on its way to the mixer is in the list too (Audio::alive). A mixer that has gone took its sounds
    // with it.
    let mut now = std::collections::HashSet::new();
    if let Some(a) = a {
        now.extend(a.alive().into_iter().filter(|h| crate::audio::MOD_HANDLES.contains(h)));
        // After the list: the mixer tells of a stolen voice before its list loses it, so a sound missing from
        // the list just read is among these if that is how it went.
        for h in a.stolen() {
            playing.taken(h);
        }
    }
    for (id, how) in playing.listed(&now) {
        host.raise("sound_end", vec![id.into(), how.into()]);
    }
}

pub(super) fn install(lua: &Lua, g: &Table, vm: &super::vm::Vm) -> mlua::Result<()> {
    let t = lua.create_table()?;
    let src = vm.src.clone();
    // The host's table; a VM made without a host (a test) has one of its own.
    let playing: Shared = lua.app_data_ref::<Shared>().map(|p| p.clone()).unwrap_or_default();
    let me = vm.manifest.id.clone();
    let p = playing.clone();
    let owner = me.clone();
    t.set(
        "play",
        lua.create_function(move |lua, (path, volume): (String, Option<f32>)| {
            if super::vm::outside(&path) {
                return Err(mlua::Error::runtime(format!("{path:?}: outside the mod's folder")));
            }
            let bytes: Vec<u8> = match &src {
                super::vm::Source::Dir(d) => super::vm::inside(d, &path)
                    .and_then(std::fs::read)
                    .map_err(|e| mlua::Error::runtime(format!("{path}: {e}")))?,
            };
            crate::audio::format::Header::parse(&bytes)
                .map_err(|e| mlua::Error::runtime(format!("{path}: {e} (16-bit PCM WAV, mono or stereo)")))?;
            let (id, voice) =
                p.borrow_mut().ask(&owner).ok_or_else(|| mlua::Error::runtime("too many sounds are playing"))?;
            let op = super::Op::Sound(Sound::File(bytes.into(), level(volume), voice));
            // Refused in the lobby: no sound is on its way then.
            super::api::push_op(lua, op).inspect_err(|_| {
                p.borrow_mut().remove(voice);
            })?;
            Ok(id)
        })?,
    )?;
    let (p, owner) = (playing.clone(), me.clone());
    t.set("playing", lua.create_function(move |_, id: u64| Ok(p.borrow().voice(&owner, id).is_some()))?)?;
    let (p, owner) = (playing.clone(), me.clone());
    t.set(
        "stop",
        lua.create_function(move |lua, id: u64| {
            let voice = p.borrow_mut().stop(&owner, id);
            if let Some(voice) = voice {
                super::api::push_op(lua, super::Op::Sound(Sound::Stop(voice)))?;
            }
            Ok(())
        })?,
    )?;
    let (p, owner) = (playing, me);
    t.set(
        "volume",
        lua.create_function(move |lua, (id, volume): (u64, f32)| {
            let voice = p.borrow().voice(&owner, id);
            if let Some(voice) = voice {
                super::api::push_op(lua, super::Op::Sound(Sound::Level(voice, level(Some(volume)))))?;
            }
            Ok(())
        })?,
    )?;
    t.set(
        "play_se",
        lua.create_function(|lua, (id, volume): (u32, Option<f32>)| {
            super::api::push_op(lua, super::Op::Sound(Sound::Se(id, level(volume))))?;
            Ok(())
        })?,
    )?;
    t.set(
        "play_ui",
        lua.create_function(|lua, id: u32| {
            super::api::push_op(lua, super::Op::Sound(Sound::Ui(id)))?;
            Ok(())
        })?,
    )?;
    let me = vm.manifest.id.clone();
    t.set(
        "music",
        lua.create_function(move |lua, id: Option<u32>| {
            let m = id.map(Music::Track);
            super::api::push_op(lua, super::Op::Music(me.clone(), m))?;
            Ok(())
        })?,
    )?;
    let me = vm.manifest.id.clone();
    t.set(
        "mute_music",
        lua.create_function(move |lua, on: Option<bool>| {
            let m = on.unwrap_or(true).then_some(Music::Mute);
            super::api::push_op(lua, super::Op::Music(me.clone(), m))?;
            Ok(())
        })?,
    )?;
    // The zone's music slots as the server set them: 1 day, 2 night, 3 solo battle, 4 party battle, 5 mount, 6 death,
    // 7 and 8 from events (0 unset).
    t.set("music_slots", lua.create_function(|lua, ()| Ok(super::api::world(lua)?.music.slots.to_vec()))?)?;
    g.set("audio", t)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::lua::{Host, api, manifest, vm};

    fn set(h: &[u32]) -> std::collections::HashSet<u32> {
        h.iter().copied().collect()
    }

    #[test]
    fn a_sound_that_leaves_the_list_ends_with_its_reason() {
        let mut p = Playing::default();
        let (id, v): (Vec<u64>, Vec<u32>) = (0..5).map(|_| p.ask("a").unwrap()).unzip();
        for &v in &v[..4] {
            p.sent(v);
        }
        // All are in the mixer's list but the last, which is still on its way to the app: none has ended.
        assert_eq!(p.listed(&set(&v[..4])), vec![]);
        assert!(p.stop("a", id[1]) == Some(v[1]) && p.stop("a", id[1]).is_none() && p.stop("b", id[2]).is_none());
        p.taken(v[2]);
        p.taken(v[1]); // stopped first: that is how it ended
        assert_eq!(p.listed(&set(&[v[3]])), vec![(id[0], "finished"), (id[1], "stopped"), (id[2], "taken")]);
        assert_eq!(p.listed(&set(&[v[3]])), vec![]);
        assert_eq!(p.listed(&set(&[])), vec![(id[3], "finished")]);
        // The one never given to the mixer is still asked for, however often the list is taken.
        assert!(p.voice("a", id[4]).is_some() && p.voice("b", id[4]).is_none() && p.voice("a", id[3]).is_none());
    }

    /// The mixer's handles go round and are used again; a mod's handle is never given twice, so one kept from a
    /// sound long ended names nothing, and a mixer handle still in use is passed over.
    #[test]
    fn a_handle_names_one_sound_for_good() {
        let mut p = Playing::default();
        let n = crate::audio::MOD_HANDLES.end - crate::audio::MOD_HANDLES.start;
        let (old, old_voice) = p.ask("a").unwrap();
        let (kept, kept_voice) = p.ask("a").unwrap();
        p.sent(old_voice);
        p.sent(kept_voice);
        assert_eq!(p.listed(&set(&[kept_voice])), vec![(old, "finished")]);
        // Every other mixer handle is used once, by another mod, and the round comes back to the first.
        for _ in 0..n - 2 {
            let (_, v) = p.ask("b").unwrap();
            p.remove(v);
        }
        let (new, new_voice) = p.ask("b").unwrap();
        assert_eq!(new_voice, old_voice);
        assert!(new > kept && p.voice("a", old).is_none() && p.stop("a", old).is_none());
        // The next passes over the one still playing.
        let (_, next) = p.ask("b").unwrap();
        assert!(next != kept_voice && next != new_voice && p.voice("a", kept) == Some(kept_voice));
    }

    /// A WAV of a hundredth of a second of silence, in a folder of its own.
    fn mod_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("vana-client-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&(36 + 960u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&96_000u32.to_le_bytes());
        wav.extend_from_slice(b"\x02\0\x10\0data");
        wav.extend_from_slice(&960u32.to_le_bytes());
        wav.resize(wav.len() + 960, 0);
        std::fs::write(dir.join("ding.wav"), wav).unwrap();
        dir
    }

    fn mod_vm(host: &Host, id: &str, dir: &std::path::Path) -> vm::Vm {
        let m = manifest::Manifest { id: id.into(), ..Default::default() };
        let vm = vm::Vm::new(m, dir.to_path_buf(), vm::Source::Dir(dir.to_path_buf())).unwrap();
        vm.lua.set_app_data(host.info.clone());
        vm.lua.set_app_data(host.playing.clone());
        api::install(&vm.lua, &vm, (serde_json::Value::Null, serde_json::Value::Null)).unwrap();
        vm
    }

    /// audio.play, playing and stop with no world lent (as in a chat filter), and a handle is its own mod's only.
    #[test]
    fn a_sound_is_asked_for_without_the_world() {
        let dir = mod_dir("audio-play");
        let host = Host::default();
        let (a, b) = (mod_vm(&host, "a", &dir), mod_vm(&host, "b", &dir));
        let h: u64 = a.lua.load(r#"h = audio.play("ding.wav"); return h"#).eval().unwrap();
        assert!(a.lua.load("return audio.playing(h)").eval::<bool>().unwrap());
        assert!(!b.lua.load(format!("audio.stop({h}); return audio.playing({h})")).eval::<bool>().unwrap());
        assert!(a.lua.load("return audio.playing(h)").eval::<bool>().unwrap());
        assert!(!a.lua.load("audio.stop(h); return audio.playing(h)").eval::<bool>().unwrap());
        let ops = std::mem::take(&mut a.st.borrow_mut().ops);
        assert!(
            matches!(ops[..], [super::super::Op::Sound(Sound::File(_, _, x)), super::super::Op::Sound(Sound::Stop(y))] if x == y)
        );
        assert!(b.st.borrow().ops.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An unloaded mod's sounds are stopped, and one it asked for that has not reached the mixer is never played.
    #[test]
    fn a_mod_that_goes_takes_its_sounds() {
        let mut host = Host::listening();
        let (a1, a2, b) = {
            let mut p = host.playing.borrow_mut();
            let h = (p.ask("a").unwrap(), p.ask("a").unwrap(), p.ask("b").unwrap());
            p.sent(h.0.1);
            p.sent(h.2.1);
            h
        };
        host.sounds.push(Sound::File(Arc::from(&b""[..]), 127, a2.1));
        unloaded(&mut host, "a");
        assert!(matches!(host.sounds[..], [Sound::File(..), Sound::Stop(h)] if h == a1.1));
        {
            let mut p = host.playing.borrow_mut();
            assert!(p.voice("a", a1.0).is_none() && p.voice("a", a2.0).is_none() && p.voice("b", b.0).is_some());
            assert_eq!(p.listed(&set(&[b.1])), vec![(a1.0, "stopped")]);
        }
        // The request of the one that was on its way is skipped: not played, and no event for it.
        host.sounds.truncate(1);
        frame(&mut host, None);
        assert_eq!(host.take_raised(), vec![("sound_end", vec![b.0.into(), "finished".into()])]);
        // At logout nothing is left, of any mod.
        let (id, voice) = host.playing.borrow_mut().ask("b").unwrap();
        host.sounds.push(Sound::Stop(voice));
        logout(&mut host, None);
        assert!(host.playing.borrow().voice("b", id).is_none() && host.sounds.is_empty());
    }

    /// With no audio device a sound fails on the frame it was asked for, and the queue is emptied.
    #[test]
    fn with_no_mixer_a_sound_fails() {
        let mut host = Host::listening();
        let (id, voice) = host.playing.borrow_mut().ask("a").unwrap();
        host.sounds.extend([Sound::File(Arc::from(&b""[..]), 127, voice), Sound::Stop(voice), Sound::Se(1, 127)]);
        frame(&mut host, None);
        assert!(host.playing.borrow().voice("a", id).is_none() && host.sounds.is_empty());
        assert_eq!(host.take_raised(), vec![("sound_end", vec![id.into(), "failed".into()])]);
        frame(&mut host, None);
        assert_eq!(host.take_raised(), vec![]);
    }
}
