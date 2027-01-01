//! Disk usage for the Installations page. Read metadata and local indices on a worker.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
struct Share {
    exclusive: u64,
    shared: u64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Report {
    rows: HashMap<String, Share>,
    exclusive: u64,
    shared: u64,
    downloads: u64,
    other: u64,
    partial: bool,
}

impl Report {
    fn total(&self) -> u64 {
        self.exclusive + self.shared + self.downloads + self.other
    }

    fn add(&mut self, size: u64, owners: &[usize], keys: &[String], download: bool) {
        if download {
            self.downloads += size;
        } else if owners.is_empty() {
            self.other += size;
        } else if let [i] = owners {
            self.exclusive += size;
            self.rows.get_mut(&keys[*i]).unwrap().exclusive += size;
        } else {
            self.shared += size;
            for i in owners {
                self.rows.get_mut(&keys[*i]).unwrap().shared += size;
            }
        }
    }
}

// Android reports allocated space in 512-byte blocks, including for sparse files.
fn allocated(m: &fs::Metadata) -> u64 {
    if !m.is_file() {
        return 0;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        m.blocks() * 512
    }
    #[cfg(not(unix))]
    {
        m.len()
    }
}

fn measure(installs: Folders, containers: &[PathBuf], count: &AtomicUsize, cancelled: impl Fn() -> bool) -> Report {
    let mut report = Report::default();
    let mut keys = Vec::new();
    let mut roots = HashMap::<PathBuf, Vec<usize>>::new();
    let mut objects = HashMap::<PathBuf, Vec<usize>>::new();
    let mut media = HashMap::<PathBuf, Vec<usize>>::new();
    // Retained bases, incomplete profiles and unused objects also occupy disk space.
    for path in containers {
        if path.is_dir() && !path.is_symlink() {
            if let Ok(dir) = path.canonicalize() {
                roots.entry(dir).or_default();
            } else {
                report.partial = true;
            }
        }
    }
    for (key, dir) in installs {
        let Ok(dir) = dir.canonicalize() else {
            report.partial = true;
            continue;
        };
        let game = dir.join("FINAL FANTASY XI");
        let i = keys.len();
        report.rows.insert(key.clone(), Share::default());
        keys.push(key);
        let managed =
            if library::is_base(&dir) { Some(dir.as_path()) } else { dir.parent().filter(|_| horizon::managed(&game)) };
        if let Some(root) = managed {
            roots.entry(root.to_owned()).or_default().push(i);
            if library::is_profile(root) || library::is_base(root) {
                match library::media_base(&game) {
                    Ok(Some(base)) => media.entry(base).or_default().push(i),
                    Ok(None) => (),
                    Err(_) => report.partial = true,
                }
                let home = root.ancestors().nth(2).unwrap();
                let pool = if library::is_base(root) { home.join("Library") } else { home.to_owned() };
                if pool.is_dir() {
                    roots.entry(pool).or_default();
                }
                match library::Index::open(&game) {
                    Ok(index) => {
                        for object in index.objects() {
                            let owners = objects.entry(object).or_default();
                            // A single profile can refer to the same object under several DAT IDs.
                            if owners.last() != Some(&i) {
                                owners.push(i);
                            }
                        }
                    }
                    Err(_) => report.partial = true,
                }
            }
        } else {
            // The selected parent may contain unrelated files on the user's device.
            for name in ["FINAL FANTASY XI", "PlayOnlineViewer", "TetraMaster", ".download", ".downloads"] {
                let path = dir.join(name);
                if path.is_dir() {
                    roots.entry(path).or_default().push(i);
                }
            }
            if !game.is_dir() {
                report.partial = true;
            }
        }
    }

    // Split each shared media tree out of the base walk. Account for it once
    // on disk and in every referencing profile, independent of scan order.
    for (base, mut users) in media {
        if let Some(owners) = roots.get(&base) {
            users.extend(owners);
        }
        let game = library::game_path(&base);
        for name in library::MEDIA_DIRS {
            let path = game.join(name);
            if path.is_dir() {
                roots.insert(path, users.clone());
            }
        }
    }
    for (root, owners) in &roots {
        let mut stack = vec![(root.clone(), false)];
        while let Some((path, downloading)) = stack.pop() {
            if cancelled() {
                report.partial = true;
                return report;
            }
            if &path != root && roots.contains_key(&path) {
                continue;
            }
            let Ok(meta) = path.symlink_metadata() else {
                report.partial = true;
                continue;
            };
            if meta.is_symlink() {
                continue;
            }
            let downloading = downloading || path.ends_with(".downloads") || path.ends_with(".download");
            let refs = objects.remove(&path);
            report.add(allocated(&meta), refs.as_ref().unwrap_or(owners), &keys, downloading);
            if meta.is_dir() {
                let Ok(entries) = fs::read_dir(&path) else {
                    report.partial = true;
                    continue;
                };
                for file in entries {
                    match file {
                        Ok(e) => stack.push((e.path(), downloading)),
                        Err(_) => report.partial = true,
                    }
                }
            } else {
                count.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    report.partial |= !objects.is_empty();
    report
}

fn size(bytes: u64) -> String {
    for (scale, unit) in [(1 << 30, "GiB"), (1 << 20, "MiB"), (1 << 10, "KiB")] {
        if bytes >= scale {
            return format!("{:.1} {unit}", bytes as f64 / scale as f64);
        }
    }
    format!("{bytes} B")
}

#[cfg(test)]
#[test]
fn pooled_objects_are_shared_between_installations_only_and_downloads_stay_separate() -> anyhow::Result<()> {
    let home = std::env::temp_dir().join(format!("vana-size-pool-{}", std::process::id()));
    let a = home.join("Library/profiles/a");
    let b = home.join("Library/profiles/b");
    let count = Arc::new(AtomicUsize::new(0));
    let scan = || {
        measure(
            vec![("a".into(), a.join("SquareEnix")), ("b".into(), b.join("SquareEnix"))],
            &[home.join("Library")],
            &count,
            || false,
        )
    };
    let shared = vec![1; 1024 * 1024];
    let single = vec![2; 2 * 1024 * 1024];
    for root in [&a, &b] {
        fs::create_dir_all(root.join("SquareEnix/FINAL FANTASY XI"))?;
        let mut index = library::Writer::open(root)?;
        index.put(Path::new("ROM/0/1.DAT"), &mut shared.as_slice())?;
        if root == &a {
            index.put(Path::new("ROM/0/2.DAT"), &mut single.as_slice())?;
            index.put(Path::new("ROM/0/3.DAT"), &mut single.as_slice())?;
        }
        index.commit()?;
    }
    fs::create_dir_all(a.join(".downloads/2"))?;
    fs::write(a.join(".downloads/2/patch.zip"), &shared)?;
    let full = scan();
    assert!(!full.partial);
    assert_eq!(size(full.shared), "1.0 MiB");
    assert_eq!(full.rows["a"].shared, full.rows["b"].shared);
    assert_eq!(size(full.rows["a"].exclusive), "2.0 MiB");
    assert_eq!(size(full.downloads), "1.0 MiB");
    let installed = full.total();
    assert!((4 * 1024 * 1024..5 * 1024 * 1024).contains(&installed));
    // An interrupted repair must not report missing files as allocated space.
    let file = library::Index::open(&b.join("SquareEnix/FINAL FANTASY XI"))?.objects().next().unwrap();
    fs::remove_file(file)?;
    let partial = scan();
    fs::remove_dir_all(home)?;
    assert!(partial.partial);
    assert_eq!(partial.shared, 0);
    assert_eq!(installed - partial.total(), 1024 * 1024);
    Ok(())
}

type Folders = Vec<(String, PathBuf)>;

pub(super) fn base_key(dir: &Path) -> String {
    format!("base/{}", dir.file_name().unwrap_or_default().to_string_lossy())
}

impl Picker {
    // Run once in the launcher's normal install slot. Do not move files
    // underneath a live DatIndex or race another installation or deletion.
    pub(super) fn share_existing_bases(&mut self, storage: &Path) {
        self.checked_bases = true;
        let Ok(home) = horizon::checked(storage, Path::new("Game/Vana/Bases")) else { return };
        let Ok(entries) = fs::read_dir(home) else { return };
        let mut bases = Vec::new();
        for entry in entries.flatten() {
            let base = entry.path();
            let game = library::game_path(&base);
            if entry.file_type().is_ok_and(|t| t.is_dir())
                && !game.is_symlink()
                && library::needs_pooling(&base)
                && game.join(crate::patch::STAMP_FILE).is_file()
                && firstrun::install_complete(&game)
            {
                bases.push(base);
            }
        }
        if bases.is_empty() {
            return;
        }
        self.go(Page::Busy);
        self.base = None;
        self.progress = Default::default();
        let progress = self.progress.clone();
        self.worker = Some(self.monitor().spawn(move || {
            for (i, base) in bases.iter().enumerate() {
                progress.check()?;
                #[cfg(target_os = "android")]
                let _change = changing(base);
                progress.report(horizon::Step::Idle, 0, 0, String::new());
                let label = format!("Organising local files · base {} of {}", i + 1, bases.len());
                progress.report(horizon::Step::ShareBase, 0, 0, label.clone());
                library::pool_base(base, |done, total| {
                    progress.check()?;
                    progress.report(horizon::Step::ShareBase, done as u64, total as u64, label.clone());
                    Ok(())
                })?;
            }
            Ok(Finished::BasesShared)
        }));
    }
}

#[test]
fn launcher_migrates_only_completed_managed_bases_once() -> anyhow::Result<()> {
    let temp = std::env::temp_dir().join(format!("vana-auto-base-{}", std::process::id()));
    let bases = temp.join("Game/Vana/Bases");
    let ready = bases.join(distribution::CAT);
    let pending = bases.join("pending");
    let imported = temp.join("SquareEnix");
    let unstamped = bases.join("other");
    for root in [&ready, &pending, &imported, &unstamped] {
        let game = root.join("FINAL FANTASY XI");
        fs::create_dir_all(game.join("ROM/0"))?;
        for name in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll", "ROM/0/1.DAT"] {
            fs::write(game.join(name), b"local")?;
        }
        if root != &unstamped {
            fs::write(game.join(crate::patch::STAMP_FILE), b"installed")?;
        }
    }
    fs::write(pending.join(".vana-installing"), b"")?;
    let mut cfg = Config::default();
    cfg.game_dir = imported.clone();
    let mut picker = Picker::dashboard(&cfg);
    picker.share_existing_bases(&temp);
    assert_eq!(picker.page, Page::Busy);
    assert!(matches!(picker.worker.take().unwrap().join().unwrap()?, Finished::BasesShared));
    assert!(library::has_index(&ready));
    for root in [&pending, &imported, &unstamped] {
        assert!(!library::has_index(root));
        assert_eq!(fs::read(root.join("FINAL FANTASY XI/ROM/0/1.DAT"))?, b"local");
    }
    let mut next = Picker::dashboard(&cfg);
    next.share_existing_bases(&temp);
    assert!(next.worker.is_none());
    fs::remove_dir_all(temp)?;
    Ok(())
}

#[test]
fn shared_media_counts_once_for_the_base_and_two_overlay_profiles() -> anyhow::Result<()> {
    let temp = std::env::temp_dir().join(format!("vana-media-sizes-{}", std::process::id()));
    let home = temp.join("Game/Vana");
    let base = home.join("Bases/test");
    let game = library::game_path(&base);
    for name in ["mov", "sound", "sound2"] {
        fs::create_dir_all(game.join(name))?;
        fs::write(game.join(name).join("fixture"), vec![3; 1 << 20])?;
    }
    library::Writer::open(&base)?.commit()?;
    let mut folders = vec![];
    for key in ["phoenix", "supernova"] {
        let root = home.join("Library/profiles").join(key);
        fs::create_dir_all(library::game_path(&root))?;
        library::Writer::open(&root)?.commit()?;
        fs::write(root.join(library::MEDIA_BASE), "test")?;
        folders.push((key.to_owned(), root.join("SquareEnix")));
    }
    let cache = Cache::new(temp.join("sizes.json"));
    let count = AtomicUsize::new(0);
    let result = cache.read(folders, &home, &count, 0);
    assert!(!result.partial);
    assert_eq!(size(result.total()), "3.0 MiB");
    assert_eq!(size(result.shared), "3.0 MiB");
    assert_eq!(result.rows.len(), 3);
    assert!(result.rows.values().all(|r| r.shared == result.shared));
    fs::remove_dir_all(temp)?;
    Ok(())
}

#[test]
fn retained_base_counts_as_an_owner_once_and_invalidates_the_library_cache() -> anyhow::Result<()> {
    let temp = std::env::temp_dir().join(format!("vana-retained-{}", std::process::id()));
    let home = temp.join("Game/Vana");
    let base = home.join("Bases/cat");
    let server = home.join("Library/profiles/cat");
    let cache = Cache::new(temp.join("sizes.json"));
    let count = AtomicUsize::new(0);
    let shared = vec![2; 1 << 20];
    let name = Path::new("ROM/0/1.DAT");
    let folders = vec![("cat".into(), server.join("SquareEnix"))];
    let read = || cache.read(folders.clone(), &home, &count, cache.revision.load(Ordering::Acquire));
    fs::create_dir_all(library::game_path(&server))?;
    let mut profile = library::Writer::open(&server)?;
    profile.put(name, &mut shared.as_slice())?;
    profile.commit()?;
    assert_eq!(read().shared, 0);
    {
        let _change = cache.writing(&base);
        let game = library::game_path(&base);
        fs::create_dir_all(game.join("ROM/0"))?;
        fs::write(game.join(name), &shared)?;
        fs::write(game.join("ROM/0/2.DAT"), vec![1; 2 << 20])?;
        library::pool_base(&base, |_, _| Ok(()))?;
    }
    let pooled = read();
    assert!(!pooled.partial);
    assert_eq!(size(pooled.total()), "3.0 MiB");
    assert_eq!(size(pooled.shared), "1.0 MiB");
    assert_eq!(size(pooled.rows["cat"].shared), "1.0 MiB");
    let measured = count.load(Ordering::Relaxed);
    assert_eq!(read().total(), pooled.total());
    assert_eq!(count.load(Ordering::Relaxed), measured);
    let mut linked = folders.clone();
    linked.push(("retail".into(), base.clone()));
    let report = cache.read(linked, &home, &count, cache.revision.load(Ordering::Acquire));
    assert_eq!(size(report.rows["retail"].exclusive), "2.0 MiB");
    assert_eq!(size(report.shared), "1.0 MiB");
    assert_eq!(report.total(), pooled.total());
    fs::remove_dir_all(temp)?;
    Ok(())
}

#[test]
fn interrupted_download_only_recounts_the_affected_installation() -> anyhow::Result<()> {
    let temp = std::env::temp_dir().join(format!("vana-parts-{}", std::process::id()));
    let path = temp.join("sizes.json");
    let a = temp.join("first");
    let b = temp.join("second");
    for game in [&a, &b] {
        fs::create_dir_all(game.join("FINAL FANTASY XI"))?;
        fs::write(game.join("FINAL FANTASY XI/game.dat"), vec![1; 1024 * 1024])?;
    }
    let folders = vec![("a".into(), a.clone()), ("b".into(), b.clone())];
    let count = Arc::new(AtomicUsize::new(0));
    let cache = Cache::new(path);
    let read = || cache.read(folders.clone(), &temp, &count, cache.revision.load(Ordering::Acquire));
    assert_eq!(size(read().total()), "2.0 MiB");
    // Outside edits to B are deliberately invisible until the user requests a scan.
    fs::write(b.join("FINAL FANTASY XI/game.dat"), vec![1; 3 * 1024 * 1024])?;
    let download = cache.writing(&a);
    fs::create_dir_all(a.join(".download"))?;
    fs::write(a.join(".download/patch.part"), vec![2; 1024 * 1024])?;
    drop(download);
    let partial = read();
    let install = cache.writing(&a);
    fs::rename(a.join(".download/patch.part"), a.join("FINAL FANTASY XI/new.dat"))?;
    drop(install);
    let installed = read();
    fs::remove_dir_all(temp)?;
    assert_eq!(size(partial.downloads), "1.0 MiB");
    assert_eq!(size(partial.total()), "3.0 MiB");
    assert_eq!(installed.downloads, 0);
    assert_eq!(size(installed.rows["a"].exclusive), "2.0 MiB");
    assert_eq!(size(installed.total()), "3.0 MiB");
    Ok(())
}

#[test]
fn sizes_follow_installs_updates_and_removals_without_a_manual_refresh() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("vana-auto-count-{}", std::process::id()));
    let folder = dir.join("profile");
    let game = folder.join("FINAL FANTASY XI");
    fs::create_dir_all(&game)?;
    fs::write(game.join("test.dat"), vec![1; 1024 * 1024])?;
    let cache = Arc::new(Cache::new(dir.join("sizes.json")));
    let mut usage = Usage { cache: cache.clone(), ..Default::default() };
    let ctx = egui::Context::default();
    let poll = |u: &mut Usage| {
        let start = std::time::Instant::now();
        loop {
            u.update(&ctx, || vec![("a".into(), folder.clone())]);
            if u.ready() || start.elapsed().as_secs() >= 3 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    poll(&mut usage);
    assert_eq!(usage.report.as_ref().unwrap().total(), 1024 * 1024);
    let update = cache.writing(&folder);
    fs::write(game.join("update.dat"), vec![1; 1024 * 1024])?;
    drop(update);
    poll(&mut usage);
    assert_eq!(usage.report.as_ref().unwrap().total(), 2 * 1024 * 1024);
    let removal = cache.writing(&folder);
    fs::remove_file(game.join("update.dat"))?;
    drop(removal);
    poll(&mut usage);
    assert_eq!(usage.report.as_ref().unwrap().total(), 1024 * 1024);
    let mut reopened = Usage { cache, ..Default::default() };
    poll(&mut reopened);
    assert_eq!(reopened.report.as_ref().unwrap().total(), 1024 * 1024);
    assert_eq!(reopened.count.load(Ordering::Relaxed), 0);
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn refresh_sizes_recounts_external_changes() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("vana-refresh-{}", std::process::id()));
    let path = dir.join("sizes.json");
    let game = dir.join("FINAL FANTASY XI");
    fs::create_dir_all(&game)?;
    let folders = vec![("a".into(), dir.clone())];
    let count = Arc::new(AtomicUsize::new(0));
    let cache = Arc::new(Cache::new(path));
    let read = || cache.read(folders.clone(), &dir, &count, cache.revision.load(Ordering::Acquire));
    fs::write(game.join("test.dat"), vec![1; 1024 * 1024])?;
    assert_eq!(size(read().total()), "1.0 MiB");
    fs::write(game.join("external.dat"), vec![1; 1024 * 1024])?;
    assert_eq!(size(read().total()), "1.0 MiB");
    let mut usage = Usage { cache: cache.clone(), ..Default::default() };
    usage.refresh();
    let latest = read();
    fs::remove_dir_all(dir)?;
    assert_eq!(size(latest.total()), "2.0 MiB");
    Ok(())
}

// A library is one unit because a second profile can change the first one's
// exclusive space. A standalone installation has no such dependency.
#[derive(Serialize, Deserialize)]
struct Snapshot {
    root: PathBuf,
    folders: Folders,
    report: Report,
}

pub(super) struct Cache {
    path: PathBuf,
    // Only workers take the scan lock. Installers can interrupt a scan without waiting for it.
    scan: Mutex<()>,
    writers: Mutex<usize>,
    revision: AtomicUsize,
}

impl Cache {
    pub(super) fn new(path: PathBuf) -> Self {
        Self { path, scan: Mutex::new(()), writers: Mutex::new(0), revision: AtomicUsize::new(0) }
    }

    fn load(&self) -> Vec<Snapshot> {
        fs::read(&self.path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self, sections: &[Snapshot]) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let temp = self.path.with_extension("tmp");
        let write = || -> anyhow::Result<()> {
            fs::create_dir_all(self.path.parent().unwrap())?;
            fs::write(&temp, serde_json::to_vec(sections)?)?;
            fs::rename(&temp, &self.path)?;
            Ok(())
        };
        if let Err(e) = write() {
            let _ = fs::remove_file(&self.path);
            log::warn!("Could not save installation sizes: {e}");
        }
    }

    // Invalidate only the affected group. The next idle worker remeasures it.
    fn writing(&self, changed: &Path) -> Change<'_> {
        let mut writers = self.writers.lock().unwrap();
        *writers += 1;
        self.revision.fetch_add(1, Ordering::Release);
        // A new base may not exist yet. Invalidate the same section as the
        // library it shares with, even before the first directory is made.
        let root = changed.ancestors().find(|path| path.ends_with("Game/Vana")).unwrap_or(changed);
        let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
        let mut sections = self.load();
        sections.retain(|s| !root.starts_with(&s.root) && !s.root.starts_with(&root));
        self.save(&sections);
        Change(self)
    }

    fn read(&self, mut folders: Folders, home: &Path, count: &AtomicUsize, revision: usize) -> Report {
        let _scan = self.scan.lock().unwrap();
        let cancelled = || revision != self.revision.load(Ordering::Acquire);
        // A queued worker may belong to a launcher that closed before the next install.
        if *self.writers.lock().unwrap() != 0 || cancelled() {
            return Report { partial: true, ..Default::default() };
        }
        let mut saved = self.load();
        let mut sections = Vec::new();
        let mut result = Report::default();
        let full = |path: PathBuf| path.canonicalize().unwrap_or(path);
        let home = full(home.to_owned());
        let library = home.join("Library");
        let bases = home.join("Bases");
        let mut groups = BTreeMap::<PathBuf, Folders>::new();
        if library.is_dir() || bases.is_dir() {
            groups.entry(home.clone()).or_default();
        }
        // A retained base is an owner even when no server points directly at
        // it. A linked base already has a row and must not count twice.
        if !bases.is_symlink()
            && let Ok(entries) = fs::read_dir(&bases)
        {
            for entry in entries.flatten() {
                let path = entry.path();
                if entry.file_type().is_ok_and(|t| t.is_dir())
                    && library::has_index(&path)
                    && !folders.iter().any(|(_, p)| full(p.clone()) == path)
                {
                    folders.push((base_key(&path), path));
                }
            }
        }
        folders.sort_unstable();
        for (key, path) in folders {
            let dir = full(path);
            let root = if dir.starts_with(&bases) || dir.starts_with(&library) {
                &home
            } else if let Some(parent) = dir.parent().filter(|_| horizon::managed(&dir.join("FINAL FANTASY XI"))) {
                if library::is_profile(parent) { parent.ancestors().nth(2).unwrap() } else { parent }
            } else {
                &dir
            };
            groups.entry(root.to_owned()).or_default().push((key, dir));
        }
        let mut changed = groups.len() != saved.len();
        for (root, folders) in groups {
            if cancelled() {
                return Report { partial: true, ..Default::default() };
            }
            let report = if let Some(i) =
                saved.iter().position(|s| s.root == root && s.folders == folders && !s.report.partial)
            {
                saved.swap_remove(i).report
            } else {
                changed = true;
                let containers = [library.clone(), bases.clone()];
                measure(folders.clone(), if root == home { &containers } else { &[] }, count, cancelled)
            };
            result.exclusive += report.exclusive;
            result.shared += report.shared;
            result.downloads += report.downloads;
            result.other += report.other;
            result.partial |= report.partial;
            result.rows.extend(report.rows.clone());
            if !report.partial {
                sections.push(Snapshot { root, folders, report });
            }
        }
        let writers = self.writers.lock().unwrap();
        if changed && *writers == 0 && !cancelled() {
            self.save(&sections);
        }
        result
    }
}

pub(in crate::client) struct Change<'a>(&'a Cache);

impl Drop for Change<'_> {
    fn drop(&mut self) {
        let mut writers = self.0.writers.lock().unwrap();
        *writers -= 1;
        self.0.revision.fetch_add(1, Ordering::Release);
    }
}

#[cfg(target_os = "android")]
static CACHE: std::sync::LazyLock<Arc<Cache>> =
    std::sync::LazyLock::new(|| Arc::new(Cache::new(config::data_dir().join("installation-sizes-v1.json"))));

#[cfg(target_os = "android")]
pub(in crate::client) fn changing(root: &Path) -> Change<'static> {
    CACHE.writing(root)
}

#[cfg(target_os = "android")]
pub(super) fn writing_files() -> bool {
    *CACHE.writers.lock().unwrap() != 0
}

pub(super) struct Usage {
    pub(super) cache: Arc<Cache>,
    revision: usize,
    count: Arc<AtomicUsize>,
    worker: Option<JoinHandle<Report>>,
    report: Option<Report>,
}

impl Default for Usage {
    fn default() -> Self {
        #[cfg(target_os = "android")]
        let cache = CACHE.clone();
        #[cfg(not(target_os = "android"))]
        let cache = Arc::new(Cache::new(PathBuf::new()));
        let revision = cache.revision.load(Ordering::Acquire);
        Self { cache, revision, count: Default::default(), worker: None, report: None }
    }
}

impl Usage {
    pub(super) fn refresh(&mut self) {
        let _lock = self.cache.writers.lock().unwrap();
        self.revision = self.cache.revision.fetch_add(1, Ordering::Release) + 1;
        self.worker = None;
        let _ = fs::remove_file(&self.cache.path);
        self.report = None;
    }

    pub(super) fn update(&mut self, ctx: &egui::Context, folders: impl FnOnce() -> Folders) {
        let revision = self.cache.revision.load(Ordering::Acquire);
        if self.revision != revision {
            self.revision = revision;
            self.worker = None;
            self.report = None;
        }
        if self.report.is_some() {
            return;
        }
        if self.worker.is_none() {
            if !self.cache.writers.try_lock().is_ok_and(|writers| *writers == 0) {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
                return;
            }
            let dirs = folders();
            self.count = Default::default();
            let count = self.count.clone();
            let home = folder_pick::storage_root().join("Game/Vana");
            let cache = self.cache.clone();
            self.worker = std::thread::Builder::new()
                .name("game-storage".into())
                .spawn(move || cache.read(dirs, &home, &count, revision))
                .ok();
        }
        if self.worker.as_ref().is_some_and(|w| !w.is_finished()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        self.report = Some(
            self.worker
                .take()
                .and_then(|w| w.join().ok())
                .unwrap_or_else(|| Report { partial: true, ..Default::default() }),
        );
    }

    pub(super) fn ready(&self) -> bool {
        self.report.is_some()
    }

    pub(super) fn detail(&self, key: &str) -> Option<String> {
        let row = self.report.as_ref()?.rows.get(key)?;
        Some(format!("{} exclusive   /   {} shared", size(row.exclusive), size(row.shared)))
    }

    pub(super) fn draw(&self, p: &egui::Painter, r: egui::Rect, u: f32) {
        use dashboard::{GOLD, MUTE, SKY};
        p.rect(
            r,
            12. * u,
            C::from_rgba_unmultiplied(6, 17, 33, 235),
            egui::Stroke::new(u, C::from_rgb(49, 81, 104)),
            egui::StrokeKind::Inside,
        );
        let at = |x, y| r.min + vec2(x, y) * u;
        let label = |y, text: &str, font, colour| {
            p.text(at(14., y), Align2::LEFT_CENTER, text, FontId::proportional(font * u), colour);
        };
        let Some(s) = &self.report else {
            label(27., "Measuring storage…", 18., C::WHITE);
            label(57., &format!("{} files checked", self.count.load(Ordering::Relaxed)), 14., MUTE);
            label(127., "You can keep using the launcher.", 13., SKY);
            return;
        };
        let total = s.total();
        label(21., &format!("{} on disk", size(total)), 19., C::WHITE);
        let mut x = 14.;
        let width = r.width() / u - 28.;
        let rows = [
            ("Exclusive", s.exclusive, SKY),
            ("Shared", s.shared, C::from_rgb(181, 154, 255)),
            ("Downloads", s.downloads, GOLD),
            ("Other game files", s.other, MUTE),
        ];
        for (i, (name, bytes, colour)) in rows.into_iter().enumerate() {
            let w = width * (bytes as f64 / total.max(1) as f64) as f32;
            if w > 0. {
                p.rect_filled(egui::Rect::from_min_size(at(x, 39.), vec2(w, 6.) * u), 0., colour);
            }
            x += w;
            let y = 62. + i as f32 * 21.;
            p.circle_filled(at(18., y), 3. * u, colour);
            p.text(at(28., y), Align2::LEFT_CENTER, name, FontId::proportional(14. * u), MUTE);
            p.text(at(width + 14., y), Align2::RIGHT_CENTER, size(bytes), FontId::proportional(14. * u), C::WHITE);
        }
        if s.partial {
            label(145., "Partial count · check game files", 12., GOLD);
        }
    }
}
