//! The game's file system: numeric file ids mapped to ROM*/dir/file.DAT, and the chunk
//! container most DATs use.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

pub(crate) mod library;

/// The updater's copy of FFXiMain.dll under a game folder: ours, where retail, Windower and Ashita never load code from.
pub const OWN_FFXIMAIN: &str = "vana-client/FFXiMain.dll";

/// The copy for the install at `ffxi_dir`, beside its stamped manifest; the client reads tables from it.
pub fn own_ffximain(ffxi_dir: &Path) -> PathBuf {
    ffxi_dir.join(OWN_FFXIMAIN)
}

/// The FFXiMain.dll the client reads: that install's copy, else the game folder's.
pub fn ffximain(ffxi_dir: &Path) -> PathBuf {
    let own = own_ffximain(ffxi_dir);
    if own.is_file() { own } else { ffxi_dir.join("FFXiMain.dll") }
}

/// The game folder a login uses (Client::game_data sets it as it opens that folder's files); none yet: the config's.
static FFXI_DIR_IN_USE: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// From here on the tables built from FFXiMain outside the client's own (DllTable) come from `ffxi_dir`'s.
pub fn use_ffxi_dir(ffxi_dir: &Path) {
    *FFXI_DIR_IN_USE.write().unwrap_or_else(|e| e.into_inner()) = Some(ffxi_dir.to_path_buf());
}

/// The "FINAL FANTASY XI" folder in use: the login's (use_ffxi_dir), else the config's.
pub fn ffxi_dir_in_use() -> PathBuf {
    FFXI_DIR_IN_USE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| crate::config::Config::load().ffxi_dir())
}

/// Bumped by dll_files_changed: the tables built before it are built again.
static DLL_GENERATION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The game files changed under the client (an update applied, a first start's install): DllTable builds its tables
/// again from the new FFXiMain.
pub fn dll_files_changed() {
    DLL_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// A table built from the FFXiMain of the game folder in use, once for each folder (a server's own folder has its
/// own DLL) and update (dll_files_changed): a login into another folder gets that DLL's table. Each is kept for the
/// whole run (a few folders and updates at most).
pub struct DllTable<T: 'static>(std::sync::Mutex<Vec<(PathBuf, u32, &'static T)>>);

impl<T: Sync + 'static> DllTable<T> {
    pub const fn new() -> Self {
        Self(std::sync::Mutex::new(Vec::new()))
    }

    /// The table for the folder in use, built from its FFXiMain (empty bytes when it cannot be read).
    pub fn get(&self, build: impl FnOnce(&[u8]) -> T) -> &'static T {
        self.get_in(&ffxi_dir_in_use(), build)
    }

    fn get_in(&self, ffxi_dir: &Path, build: impl FnOnce(&[u8]) -> T) -> &'static T {
        let g = DLL_GENERATION.load(std::sync::atomic::Ordering::Relaxed);
        let mut t = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, v)) = t.iter().find(|(d, k, _)| d == ffxi_dir && *k == g) {
            return v;
        }
        let v: &'static T = Box::leak(Box::new(build(&std::fs::read(ffximain(ffxi_dir)).unwrap_or_default())));
        t.retain(|(d, _, _)| d != ffxi_dir);
        t.push((ffxi_dir.to_path_buf(), g, v));
        v
    }
}

const MAX_ROM: u8 = 10;

/// `VTABLE{n}.DAT` holds one byte per file id (the ROM number when present);
/// `FTABLE{n}.DAT` a u16 per id: `dir << 7 | file`.
pub struct DatIndex {
    root: PathBuf,
    library: library::Index,
    /// Per file id: (rom number, packed dir/file); rom 0 means absent.
    entries: Vec<(u8, u16)>,
    /// The enabled mods (config `mods`; FFXI_NO_MODS turns them off), scanned once per process.
    overlays: Option<std::sync::Arc<overlay::Overlays>>,
}

impl DatIndex {
    pub fn open(ffxi_dir: &Path) -> Result<Self> {
        Self::open_with(ffxi_dir, crate::config::enabled_mod_dirs())
    }

    /// The install's file tables, then the ids they lack from the packs' own tables (`packs`, highest priority first),
    /// and the packs' files over them.
    fn open_with(ffxi_dir: &Path, packs: Vec<PathBuf>) -> Result<Self> {
        let mut entries = tables(ffxi_dir, false)?;
        if entries.is_empty() {
            bail!("no VTABLE.DAT under {}", ffxi_dir.display());
        }
        for pack in &packs {
            match tables(pack, true) {
                Ok(t) => add_new_ids(&mut entries, &t),
                Err(e) => log::warn!("overlays: {}: {e:#}", pack.display()),
            }
        }
        let overlays = if packs.is_empty() { None } else { Self::overlays(ffxi_dir, &packs, &entries) };
        Ok(Self { root: ffxi_dir.to_path_buf(), library: library::Index::open(ffxi_dir)?, entries, overlays })
    }

    /// The packs' files by these ids: one scan for each install (a server's own game folder has its own file tables)
    /// while the enabled packs stay the same; every install shares the one mod list.
    fn overlays(ffxi_dir: &Path, dirs: &[PathBuf], entries: &[(u8, u16)]) -> Option<std::sync::Arc<overlay::Overlays>> {
        use std::sync::{Arc, Mutex, OnceLock};
        type Scan = (PathBuf, Vec<PathBuf>, Arc<overlay::Overlays>);
        static SCANNED: OnceLock<Mutex<Vec<Scan>>> = OnceLock::new();
        let mut s = SCANNED.get_or_init(Default::default).lock().unwrap();
        if let Some((_, _, o)) = s.iter().find(|(r, d, _)| r == ffxi_dir && d == dirs) {
            return Some(o.clone());
        }
        let ids: std::collections::HashMap<(u8, u16), u32> =
            entries.iter().enumerate().filter(|(_, e)| e.0 != 0).map(|(i, &e)| (e, i as u32)).collect();
        let o = Arc::new(overlay::Overlays::scan(dirs, &ids, crate::config::merged_dir()));
        s.retain(|(r, _, _)| r != ffxi_dir);
        s.push((ffxi_dir.to_path_buf(), dirs.to_vec(), o.clone()));
        Some(o)
    }

    /// The install alone, no mods (texture exports for packs).
    pub fn open_stock(ffxi_dir: &Path) -> Result<Self> {
        Self::open_with(ffxi_dir, Vec::new())
    }
    /// The "FINAL FANTASY XI" folder it was opened on.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder that holds "FINAL FANTASY XI" (the PlayOnline Viewer's files sit beside it).
    pub fn game_dir(&self) -> &Path {
        self.root.parent().unwrap_or(&self.root)
    }

    /// A game-root file (cursors and the like), from the highest-priority mod that has one.
    pub fn root_file(&self, name: &str) -> PathBuf {
        self.overlays.as_ref().and_then(|o| o.root_file(name)).unwrap_or_else(|| self.root.join(name))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Different IDs often share a DAT. Visit each file once, in ROM and directory order.
    pub fn mapped_files(&self) -> (usize, Vec<u32>) {
        let mut files = std::collections::BTreeMap::new();
        let mut mapped = 0;
        for (id, &entry) in self.entries.iter().enumerate() {
            if entry.0 != 0 {
                mapped += 1;
                files.insert(entry, id as u32);
            }
        }
        (mapped, files.into_values().collect())
    }

    pub fn path(&self, id: u32) -> Option<PathBuf> {
        let &(rom, packed) = self.entries.get(id as usize)?;
        if rom == 0 {
            return None;
        }
        let stock = self.library.path(rom, packed).unwrap_or_else(|| {
            let rom_dir = if rom == 1 { "ROM".to_string() } else { format!("ROM{rom}") };
            self.root.join(rom_dir).join((packed >> 7).to_string()).join(format!("{}.DAT", packed & 0x7F))
        });
        match &self.overlays {
            Some(o) if o.has(id) => Some(o.resolve(id, &stock).unwrap_or(stock)),
            _ => Some(stock),
        }
    }

    pub fn read(&self, id: u32) -> Result<Vec<u8>> {
        let path = self.path(id).with_context(|| format!("file id {id} is not in the index"))?;
        std::fs::read(&path).with_context(|| format!("reading {}", path.display()))
    }
}

/// The file tables under `root` (an install, or a pack laid out as one): per file id (rom, dir << 7 | file), rom 0
/// absent. ROM1's are VTABLE.DAT / FTABLE.DAT at the root, ROMn's VTABLEn.DAT / FTABLEn.DAT in ROMn.
fn tables(root: &Path, is_pack: bool) -> Result<Vec<(u8, u16)>> {
    let mut entries: Vec<(u8, u16)> = Vec::new();
    for rom in 1..=MAX_ROM {
        let (dir, suffix) = if rom == 1 {
            (Some(root.to_path_buf()), String::new())
        } else {
            (find(root, &format!("ROM{rom}")), rom.to_string())
        };
        let Some(vpath) = dir.as_deref().and_then(|d| find(d, &format!("VTABLE{suffix}.DAT"))) else { continue };
        let fpath = dir.as_deref().and_then(|d| find(d, &format!("FTABLE{suffix}.DAT")));
        let v = std::fs::read(&vpath)?;
        let f = std::fs::read(fpath.with_context(|| format!("{} has no FTABLE beside it", vpath.display()))?)?;
        if f.len() < v.len() * 2 {
            bail!("{} is shorter than its VTABLE", vpath.display());
        }
        if entries.len() < v.len() {
            entries.resize(v.len(), (0, 0));
        }
        for (id, &present) in v.iter().enumerate() {
            if present != 0 {
                let target_rom = if is_pack {
                    rom
                } else {
                    if present > MAX_ROM {
                        bail!("{}: resource {id} references unsupported ROM {present}", vpath.display());
                    }
                    present
                };
                entries[id] = (target_rom, u16::from_le_bytes([f[id * 2], f[id * 2 + 1]]));
            }
        }
    }
    Ok(entries)
}

/// A pack's ids that the tables so far lack (new files, as a server's added faces): an id they have stays theirs (a
/// pack's copy of an older table never moves a file SE has since), as does a place a file already has.
fn add_new_ids(entries: &mut Vec<(u8, u16)>, pack: &[(u8, u16)]) {
    let used: std::collections::HashSet<(u8, u16)> = entries.iter().copied().filter(|e| e.0 != 0).collect();
    for (id, &e) in pack.iter().enumerate() {
        if e.0 == 0 || used.contains(&e) || entries.get(id).is_some_and(|x| x.0 != 0) {
            continue;
        }
        if entries.len() <= id {
            entries.resize(id + 1, (0, 0));
        }
        entries[id] = e;
    }
}

/// `name` in `dir`, any case (packs made on Windows).
fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.is_file() || exact.is_dir() {
        return Some(exact);
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
}

/// Installed-content mask (FFXiMain DAT_10444110 + 0x10, FUN_101b9b80) for the ROMs present.
pub fn installed_mask(rom: impl Fn(u32) -> bool) -> u32 {
    let mut m = 1;
    for n in 2..=13 {
        if !rom(n) {
            continue;
        }
        m |= match n {
            2..=5 => 1 << (n - 1),
            // ROM6..8 count only with ROM2.
            6..=8 if m & 2 != 0 => 1 << (n - 1),
            6..=8 => 0,
            _ => 1 << (n + 2),
        };
    }
    // The three Abyssea bits come with ROM2 and ROM5.
    if m & 0x12 == 0x12 {
        m |= 0x700;
    }
    m
}

/// The installed mask of an install directory: ROMn counts when its VTABLE and FTABLE are there.
pub fn installed(ffxi_dir: &Path) -> u32 {
    installed_mask(|n| {
        let d = ffxi_dir.join(format!("ROM{n}"));
        d.join(format!("VTABLE{n}.DAT")).is_file() && d.join(format!("FTABLE{n}.DAT")).is_file()
    })
}

/// One chunk: 16-byte header (4-char name, u32 `type:7 | size_in_16_byte_units:19`, 8 reserved).
#[derive(Debug, Clone, Copy)]
pub struct Chunk<'a> {
    pub name: [u8; 4],
    pub kind: u8,
    /// Payload after the header.
    pub data: &'a [u8],
    pub offset: usize,
}

impl Chunk<'_> {
    pub fn name(&self) -> String {
        let end = self.name.iter().position(|&b| b == 0).unwrap_or(4);
        String::from_utf8_lossy(&self.name[..end]).into_owned()
    }
}

pub fn chunks(file: &[u8]) -> Result<Vec<Chunk<'_>>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 16 <= file.len() {
        let word = u32::from_le_bytes(file[at + 4..at + 8].try_into().unwrap());
        let size = (((word >> 7) & 0x7FFFF) as usize) * 16;
        if size < 16 || at + size > file.len() {
            bail!("bad chunk size {size} at offset {at:#x}");
        }
        out.push(Chunk {
            name: file[at..at + 4].try_into().unwrap(),
            kind: (word & 0x7F) as u8,
            data: &file[at + 16..at + size],
            offset: at,
        });
        at += size;
    }
    Ok(out)
}

pub mod actions;
pub mod animpack;
pub mod autotrans;
pub mod battle;
pub mod blumagic;
pub mod bump;
pub mod character;
pub mod collision;
pub mod cursor;
pub mod dancer;
pub mod dialog;
pub mod effect;
pub mod event;
pub mod event_ops;
pub mod font;
pub mod furniture;
pub mod generator;
pub mod items;
pub mod journal;
pub mod lang;
pub mod maze;
pub mod merits;
pub mod motionfile;
pub mod msg;
pub mod msgfmt;
pub mod msgshift;
pub mod names;
pub mod npc;
pub mod overlay;
pub mod recasts;
pub mod roe;
pub mod sched;
pub mod skillchains;
pub mod statusinfo;
pub mod tables;
pub mod texmip;
pub mod title;
pub mod tpoints;
pub mod ui;
pub mod weather;
pub mod zone;

#[cfg(test)]
mod fuzz;

#[cfg(test)]
mod tests {
    use super::*;

    /// A pack's own tables add the ids the install lacks and its files serve them whole; ids and places the install
    /// has stay the install's, and the install alone knows none of the pack's.
    #[test]
    fn a_pack_adds_new_ids_from_its_tables() {
        let dir = std::env::temp_dir().join(format!("vana-pack-ids-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let table = |d: &Path, rom: u8, v: &str, f: &str, ids: &[(usize, u16)], len: usize| {
            std::fs::create_dir_all(d).unwrap();
            let (mut vt, mut ft) = (vec![0u8; len], vec![0u8; len * 2]);
            for &(id, packed) in ids {
                vt[id] = rom;
                ft[id * 2..id * 2 + 2].copy_from_slice(&packed.to_le_bytes());
            }
            std::fs::write(d.join(v), vt).unwrap();
            std::fs::write(d.join(f), ft).unwrap();
        };
        let (install, pack) = (dir.join("install"), dir.join("pack"));
        table(&install, 1, "VTABLE.DAT", "FTABLE.DAT", &[(2, 1 << 7 | 5)], 8);
        table(&install.join("ROM9"), 9, "VTABLE9.DAT", "FTABLE9.DAT", &[(3, 1 << 7 | 5)], 8);
        // The pack's id 2 would move a stock file and its id 11 takes stock's place: both left out.
        table(&pack.join("rom9"), 1, "vtable9.dat", "ftable9.dat", &[(2, 7), (10, 100 << 7), (11, 1 << 7 | 5)], 12);
        let face = pack.join("rom9/100/0.DAT");
        std::fs::create_dir_all(face.parent().unwrap()).unwrap();
        std::fs::write(&face, b"face").unwrap();
        let idx = DatIndex::open_with(&install, vec![pack.clone()]).unwrap();
        assert_eq!(idx.path(10), Some(face));
        assert_eq!(idx.path(2), Some(install.join("ROM/1/5.DAT")));
        assert_eq!(idx.path(11), None);
        assert_eq!(DatIndex::open_with(&install, Vec::new()).unwrap().path(10), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shared_profiles_resolve_immutable_dats_through_their_own_tables() -> Result<()> {
        use std::fs;
        let dir = std::env::temp_dir().join(format!("vana-shared-rom-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let install = |name: &str, file: u8, bytes: &[u8]| -> Result<DatIndex> {
            let root = dir.join("Library/profiles").join(name);
            let game = root.join("SquareEnix/FINAL FANTASY XI");
            fs::create_dir_all(&game)?;
            fs::write(game.join("VTABLE.DAT"), [1])?;
            fs::write(game.join("FTABLE.DAT"), [file, 0])?;
            fs::write(game.join("FFXiMain.dll"), name)?;
            let mut writer = library::Writer::open(&root)?;
            assert!(writer.put(Path::new(&format!("ROM/0/{file}.DAT")), &mut &bytes[..])?);
            writer.commit()?;
            DatIndex::open_stock(&game)
        };
        let a = install("one", 1, b"common")?;
        let b = install("two", 3, b"common")?;
        assert_eq!(a.path(0), b.path(0));
        assert_eq!(fs::read(ffximain(a.root()))?, b"one");
        assert_eq!(fs::read(ffximain(b.root()))?, b"two");
        let updated = install("two", 3, b"patch")?;
        assert_eq!(updated.read(0)?, b"patch");
        assert_eq!(b.read(0)?, b"common");
        assert_eq!(DatIndex::open_stock(a.root())?.read(0)?, b"common");
        let mut writer = library::Writer::open(&dir.join("Library/profiles/one"))?;
        for name in ["FFXiMain.dll", "FTABLE.DAT", "ROM2/VTABLE2.DAT", "ROM/0/128.DAT", "ROM/../1.DAT"] {
            assert!(!writer.put(Path::new(name), &mut &b"private"[..])?);
        }
        fs::write(a.path(0).unwrap(), b"broken")?;
        let repaired = install("three", 1, b"common")?;
        assert_eq!(repaired.read(0)?, b"common");
        assert_eq!(DatIndex::open_stock(a.root())?.read(0)?, b"common");
        assert_eq!(updated.read(0)?, b"patch");
        fs::write(dir.join("Library/profiles/one/.vana-rom-v1.json"), br#"{"65537":"../escape"}"#)?;
        assert!(DatIndex::open_stock(a.root()).is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn repeated_vtable_entry_reads_the_rom_named_by_the_byte() -> Result<()> {
        use std::fs;
        let root = std::env::temp_dir().join(format!("vana-repeated-rom-{}", std::process::id()));
        fs::create_dir(&root)?;
        fs::create_dir_all(root.join("ROM/27"))?;
        fs::write(root.join("ROM/27/103.DAT"), b"original")?;
        fs::write(root.join("VTABLE.DAT"), [1])?;
        fs::write(root.join("FTABLE.DAT"), [0xe7, 0x0d])?;
        let later = root.join("ROM9");
        fs::create_dir(&later)?;
        fs::write(later.join("VTABLE9.DAT"), [1])?;
        fs::write(later.join("FTABLE9.DAT"), [0xe7, 0x0d])?;
        let result = DatIndex::open_stock(&root)?.read(0);
        fs::remove_dir_all(root)?;
        assert_eq!(result?, b"original");
        Ok(())
    }

    #[test]
    fn shared_index_keeps_the_offset_from_the_winning_pair() -> Result<()> {
        use std::fs;
        let dir = std::env::temp_dir().join(format!("vana-cross-table-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let root = dir.join("Library/profiles/test");
        let game = root.join("SquareEnix/FINAL FANTASY XI");
        let later = game.join("ROM9");
        fs::create_dir_all(&later)?;
        fs::write(game.join("VTABLE.DAT"), [1, 1])?;
        fs::write(game.join("FTABLE.DAT"), [2, 0, 2, 0])?;
        fs::write(later.join("VTABLE9.DAT"), [1, 0])?;
        fs::write(later.join("FTABLE9.DAT"), [3, 0, 0, 0])?;
        let mut writer = library::Writer::open(&root)?;
        writer.put(Path::new("ROM/0/2.DAT"), &mut &b"base"[..])?;
        writer.put(Path::new("ROM/0/3.DAT"), &mut &b"override"[..])?;
        writer.commit()?;
        let index = DatIndex::open_stock(&game)?;
        let overridden = index.read(0);
        let retained = index.read(1);
        fs::remove_dir_all(dir)?;
        assert_eq!(overridden?, b"override");
        assert_eq!(retained?, b"base");
        Ok(())
    }

    #[test]
    fn unsupported_rom_reports_the_table_and_resource() -> Result<()> {
        use std::fs;
        let root = std::env::temp_dir().join(format!("vana-invalid-rom-{}", std::process::id()));
        fs::create_dir(&root)?;
        fs::write(root.join("VTABLE.DAT"), [0, 11])?;
        fs::write(root.join("FTABLE.DAT"), [0; 4])?;
        let result = DatIndex::open_stock(&root);
        fs::remove_dir_all(root)?;
        let error = result.err().expect("unsupported ROM accepted").to_string();
        assert!(error.contains("VTABLE.DAT") && error.contains("resource 1") && error.contains("ROM 11"), "{error}");
        Ok(())
    }

    #[test]
    fn rom10_extends_and_overrides_the_index() {
        let root = std::env::temp_dir().join(format!("vana-rom10-{}", std::process::id()));
        let rom = root.join("ROM10");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&rom).unwrap();
        std::fs::write(root.join("VTABLE.DAT"), [1, 1]).unwrap();
        std::fs::write(root.join("FTABLE.DAT"), [1, 0, 2, 0]).unwrap();
        let base = DatIndex::open_stock(&root).unwrap();
        assert_eq!(base.path(1), Some(root.join("ROM/0/2.DAT")));
        assert_eq!(base.path(2), None);

        std::fs::write(rom.join("VTABLE10.DAT"), [0, 10, 10]).unwrap();
        std::fs::write(rom.join("FTABLE10.DAT"), [0, 0, 128, 0, 129, 0]).unwrap();
        let index = DatIndex::open_stock(&root).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(index.path(0), Some(root.join("ROM/0/1.DAT")));
        assert_eq!(index.path(1), Some(rom.join("1/0.DAT")));
        assert_eq!(index.path(2), Some(rom.join("1/1.DAT")));
    }

    /// A DLL table is built once for each game folder, from that folder's FFXiMain.
    #[test]
    fn dll_table_per_folder() {
        let base = std::env::temp_dir().join(format!("vana-dlltable-{}", std::process::id()));
        let (a, b) = (base.join("a"), base.join("b"));
        for (d, dll) in [(&a, b"AAAA".as_slice()), (&b, b"BB".as_slice())] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("FFXiMain.dll"), dll).unwrap();
        }
        static T: DllTable<usize> = DllTable::new();
        let mut built = 0;
        let mut len = |d: &[u8]| {
            built += 1;
            d.len()
        };
        assert_eq!(*T.get_in(&a, &mut len), 4);
        assert_eq!(*T.get_in(&b, &mut len), 2);
        assert_eq!(*T.get_in(&a, &mut len), 4);
        assert_eq!(built, 2);
        // An update: built again from the new DLL.
        std::fs::write(a.join("FFXiMain.dll"), b"AAAAAA").unwrap();
        dll_files_changed();
        assert_eq!(*T.get_in(&a, |d| d.len()), 6);
        assert_eq!(*T.get_in(&base.join("none"), |d| d.len()), 0);
        let _ = std::fs::remove_dir_all(&base);
    }
}
