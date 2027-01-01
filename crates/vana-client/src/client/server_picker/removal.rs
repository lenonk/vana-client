//! Confirm removal against the exact game folder shown to the player.
use super::*;
use anyhow::{Context, ensure};
use std::{fs, sync::mpsc, time::Duration};

#[derive(Clone)]
pub(super) struct Removal {
    pub(super) spare_base: bool,
    target: PathBuf,
    affected: Vec<ServerProfile>,
    imported: bool,
    storage: PathBuf,
    identity: (u64, u64),
}

fn checked(storage: &Path, target: &Path) -> anyhow::Result<(u64, u64)> {
    let rel = target.strip_prefix(storage).context("Outside device storage")?;
    ensure!(storage.is_absolute() && rel.components().count() >= 2 && !storage.is_symlink(), "Invalid game folder");
    let path = horizon::checked(storage, rel)?;
    ensure!(path.is_dir() && path.canonicalize()?.starts_with(storage.canonicalize()?), "Game folder unavailable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = path.symlink_metadata()?;
        Ok((m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    Ok((0, 0))
}

// Keep deletion itself inside std's symlink-safe remove_dir_all. The sampler
// only reads directory counts, never a second list of paths to delete.
#[derive(Default)]
struct FileCounts {
    folders: Vec<(PathBuf, u64, Option<std::time::SystemTime>)>,
    total: u64,
}

impl FileCounts {
    fn scan(root: &Path, progress: &horizon::Progress) -> anyhow::Result<Self> {
        let mut counts = Self::default();
        let mut pending = vec![root.to_owned()];
        while let Some(dir) = pending.pop() {
            let files = count_files(&dir, |child| pending.push(child.path()))?;
            if files > 0 {
                let modified = dir.symlink_metadata()?.modified().ok();
                counts.folders.push((dir, files, modified));
                counts.total += files;
                progress.note(format!("Counting files…  {} found", counts.total));
            }
        }
        Ok(counts)
    }

    // Traversal order is platform-dependent. Drop missing directories and
    // recount only those that changed, never walking the whole tree twice.
    fn removed(&mut self) -> u64 {
        let mut left = 0;
        self.folders.retain_mut(|(dir, count, modified)| {
            let meta = dir.symlink_metadata();
            if meta.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
                return false;
            }
            if let Ok(meta) = meta
                && meta.is_dir()
                && (modified.is_none() || meta.modified().ok() != *modified)
                && let Ok(remaining) = count_files(dir, |_| {})
            {
                *count = remaining.min(*count);
                *modified = meta.modified().ok();
            }
            left += *count;
            *count != 0
        });
        self.total - left
    }
}

fn count_files(dir: &Path, mut child: impl FnMut(fs::DirEntry)) -> std::io::Result<u64> {
    let mut files = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            child(entry);
        } else {
            files += 1;
        }
    }
    Ok(files)
}

impl Removal {
    fn exclusive_objects(&self) -> anyhow::Result<std::collections::HashSet<PathBuf>> {
        if !library::is_profile(&self.target) && !library::is_base(&self.target) {
            return Ok(Default::default());
        }
        let index = library::Index::open(&library::game_path(&self.target))?;
        library::exclusive_objects(&self.target, index.objects().collect())
    }

    fn delete(self, progress: &horizon::Progress) -> anyhow::Result<Vec<ServerProfile>> {
        let exclusive = self.exclusive_objects().unwrap_or_default();
        let mut counts = FileCounts::scan(&self.target, progress).context("Could not count game files")?;
        let total = counts.total + exclusive.len() as u64;
        let report = |done| {
            progress.report(horizon::Step::Remove, done, total, format!("{done} of {total} files removed"));
        };
        report(0);
        ensure!(
            checked(&self.storage, &self.target)? == self.identity,
            "Folder changed. Review the installation again."
        );
        #[cfg(target_os = "android")]
        let _change = super::changing_files(&self.target);
        std::thread::scope(|scope| {
            let (finished, stop) = mpsc::channel::<()>();
            let observer = &mut counts;
            let update = &report;
            scope.spawn(move || {
                while matches!(stop.recv_timeout(Duration::from_secs(1)), Err(mpsc::RecvTimeoutError::Timeout)) {
                    update(observer.removed());
                }
            });
            let result = fs::remove_dir_all(&self.target);
            drop(finished);
            result
        })
        .context("Could not remove the game folder")?;
        let mut done = counts.total;
        report(done);
        for object in exclusive {
            if object.is_file()
                && !object.is_symlink()
                && !object.parent().unwrap().is_symlink()
                && checked(&self.storage, object.parent().unwrap()).is_ok()
                && fs::remove_file(object).is_ok()
            {
                done += 1;
                report(done);
            }
        }
        Ok(self.affected)
    }
}

impl Picker {
    pub(super) fn remove_page(&mut self, ui: &mut Ui, u: f32, cfg: &Config) -> Action {
        let Some(plan) = &self.removal else { return self.back() };
        let last = self.page == Page::ConfirmDelete;
        let imported = plan.imported;
        let warning = C::from_rgb(255, 170, 163);
        if plan.spare_base {
            ui.label("Delete the Square Enix base and its installer files? Other installations keep their shared files. A later installation may download the base again.");
        } else if last {
            ui.label(RichText::new("Permanently delete imported files?").size(18. * u).color(warning));
            ui.label("This folder came from outside Vana. All files inside it, including local settings and mods, will be lost. This cannot be undone.");
        } else if imported {
            ui.label("Unlink to keep the files on your phone, or review permanent deletion.");
        } else {
            ui.label("Permanently delete this installation, including its local settings and downloads. Files still used by other library profiles are kept.");
        }
        ui.label(RichText::new(plan.target.display().to_string()).color(dashboard::SKY));
        let others = &plan.affected[usize::from(!plan.spare_base)..];
        if !others.is_empty() {
            let names = others.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
            ui.label(
                RichText::new(format!("Deleting this folder also leaves these servers needing files: {names}"))
                    .color(warning),
            );
        }
        if self.nav.button(ui, u, "Cancel", "Keep the installation") {
            if last {
                self.previous();
            }
            return self.previous();
        }
        if imported && !last {
            if self.nav.button(ui, u, "Unlink only", "Leave all files in place") {
                return Action::Removed(vec![self.chosen.clone()]);
            }
            if self.nav.button(ui, u, "Review deletion", "Permanently remove the game folder") {
                self.go(Page::ConfirmDelete);
            }
        } else if self.nav.button(ui, u, "Delete permanently", "This cannot be undone") {
            let next = self.review_folder(cfg, &plan.storage, plan.spare_base.then(|| plan.target.clone()));
            if !next.is_ok_and(|now| {
                now.target == plan.target
                    && now.identity == plan.identity
                    && now.imported == plan.imported
                    && now.affected.iter().map(ServerProfile::key).eq(plan.affected.iter().map(ServerProfile::key))
            }) {
                self.note = "Installation changed. Go back and review it again.".into();
                return Action::Stay;
            }
            let plan = plan.clone();
            self.go(Page::Busy);
            self.base = None;
            self.progress = Default::default();
            let progress = self.progress.clone();
            progress.report(horizon::Step::Remove, 0, 0, "Checking shared files…".into());
            self.worker = Some(self.monitor().spawn(move || plan.delete(&progress).map(Finished::Removed)));
        }
        Action::Stay
    }

    pub(in crate::client) fn finish_removal(&mut self, cfg: &mut Config, profiles: Vec<ServerProfile>) {
        let current = ServerProfile::from_config(cfg).key();
        for p in profiles {
            let key = p.key();
            if current == key {
                cfg.login_game_dir = None;
                cfg.login_version = None;
            }
            if key == self.retail.key() {
                cfg.game_dir = config::default_game_dir();
            } else {
                cfg.server_profiles.entry(key.clone()).or_insert(p);
            }
            cfg.server_game_dirs.remove(&key);
            cfg.server_files_needed.insert(key);
        }
        crate::dat::dll_files_changed();
        self.removal = None;
        self.storage = Default::default();
        self.history = vec![(Page::Dashboard, 2)];
        self.enter(Page::Library);
    }

    pub(super) fn start_removal(&mut self, cfg: &Config) {
        match self.review_removal(cfg, &folder_pick::storage_root()) {
            Ok(plan) => {
                self.removal = Some(plan);
                self.go(Page::Remove);
            }
            Err(e) => self.note = format!("{e:#}"),
        }
    }

    fn review_removal(&self, cfg: &Config, storage: &Path) -> anyhow::Result<Removal> {
        self.review_folder(cfg, storage, None)
    }

    pub(super) fn base_button(&mut self, ui: &mut Ui, u: f32, cfg: &Config) {
        let storage = folder_pick::storage_root();
        let home = storage.join("Game/Vana/Bases");
        for name in [distribution::CAT, config::OLD_CATSEYE] {
            let base = home.join(name);
            if !base.is_dir()
                || base.is_symlink()
                || (!firstrun::install_complete(&base.join("FINAL FANTASY XI"))
                    && !firstrun::interrupted_install(&base))
            {
                continue;
            }
            let detail =
                self.storage.detail(&storage::base_key(&base)).unwrap_or_else(|| format!("Review removal  /  {name}"));
            if self.nav.button(ui, u, "Square Enix base", &detail) {
                match self.review_folder(cfg, &storage, Some(base)) {
                    Ok(plan) => {
                        self.removal = Some(plan);
                        self.go(Page::Remove);
                    }
                    Err(e) => self.note = format!("{e:#}"),
                }
                break;
            }
        }
    }

    fn review_folder(&self, cfg: &Config, storage: &Path, spare: Option<PathBuf>) -> anyhow::Result<Removal> {
        let spare_base = spare.is_some();
        let dir = spare.or_else(|| self.dir(cfg)).context("Choose an installation first")?;
        let game = dir.join("FINAL FANTASY XI");
        let home = storage.join("Game/Vana");
        let parent = dir.parent().context("Invalid installation")?;
        let managed = dir.ends_with("SquareEnix")
            && horizon::installed_source(&dir).is_some()
            && (parent.parent() == Some(home.join("Library/profiles").as_path())
                || parent.parent() == Some(home.join("Servers").as_path())
                || parent == storage.join("Game/HorizonXI-Vana"));
        let base = dir.parent() == Some(home.join("Bases").as_path());
        ensure!(!spare_base || base, "Unexpected base location");
        let imported = !managed && !base;
        let target = if managed {
            parent.to_owned()
        } else if base {
            dir.clone()
        } else {
            game.clone()
        };
        let identity = checked(storage, &target)?;
        ensure!(
            managed || base || game.join("FTABLE.DAT").is_file() && game.join("VTABLE.DAT").is_file(),
            "Could not verify the game folder"
        );
        let mut affected = if spare_base { vec![] } else { vec![self.chosen.clone()] };
        let actual = target.canonicalize()?;
        for p in self.private.iter().chain(&self.retired).chain(std::iter::once(&self.retail)) {
            if !spare_base && p.key() == self.chosen.key() {
                continue;
            }
            if let Some(other) = Self::folder_for(cfg, p) {
                let path = other.join("FINAL FANTASY XI");
                if path.starts_with(&target)
                    || path.canonicalize().is_ok_and(|o| o.starts_with(&actual))
                    || (base
                        && library::media_source(&path)?
                            .is_some_and(|b| b == target || b.canonicalize().is_ok_and(|p| p == actual)))
                {
                    affected.push(p.clone());
                }
            }
        }
        Ok(Removal { spare_base, target, affected, imported, storage: storage.to_owned(), identity })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_samples_partial_folders_and_whole_directories_without_double_counting() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("vana-removal-count-{}", std::process::id()));
        fs::create_dir_all(root.join("ROM/1"))?;
        for name in ["ROM/1/a", "ROM/1/b", "ROM/c"] {
            fs::write(root.join(name), b"file")?;
        }
        let mut counts = FileCounts::scan(&root, &Default::default())?;
        assert_eq!(counts.total, 3);
        assert_eq!(counts.removed(), 0);
        // Some file systems only change directory timestamps once per second.
        std::thread::sleep(Duration::from_millis(1050));
        fs::remove_file(root.join("ROM/1/a"))?;
        assert_eq!(counts.removed(), 1);
        assert_eq!(counts.removed(), 1);
        fs::remove_dir_all(root.join("ROM/1"))?;
        assert_eq!(counts.removed(), 2);
        fs::remove_dir_all(root)?;
        assert_eq!(counts.removed(), 3);
        Ok(())
    }

    #[test]
    fn removal_reports_actual_deleted_files_including_nested_media() -> anyhow::Result<()> {
        let storage = std::env::temp_dir().join(format!("vana-removal-meter-{}", std::process::id()));
        let dir = storage.join("game");
        let game = dir.join("FINAL FANTASY XI");
        fs::create_dir_all(game.join("sound/one"))?;
        fs::create_dir_all(game.join("empty"))?;
        for file in ["FTABLE.DAT", "VTABLE.DAT", "sound/one/music", "sound/one/effects"] {
            fs::write(game.join(file), b"test")?;
        }
        let cfg = Config { game_dir: dir, ..Default::default() };
        let mut picker = Picker::dashboard(&cfg);
        picker.chosen = picker.retail.clone();
        let plan = picker.review_removal(&cfg, &storage)?;
        picker.enter(Page::Busy);
        plan.delete(&picker.progress)?;
        assert!(!game.exists());
        fs::remove_dir_all(storage)?;
        let status = picker.install_status().expect("Removal must report file progress");
        assert_eq!(status.label(), "Remove game files");
        assert!(!status.can_stop);
        let transfer = picker.progress.transfer.lock().unwrap();
        assert_eq!((transfer.done, transfer.total), (4, 4));
        Ok(())
    }

    #[test]
    fn last_owner_can_be_a_base_or_a_profile() -> anyhow::Result<()> {
        let storage = std::env::temp_dir().join(format!("vana-base-remove-{}", std::process::id()));
        let home = storage.join("Game/Vana");
        let base = home.join("Bases").join(distribution::CAT);
        let server = home.join("Library/profiles").join(distribution::CAT);
        for base_first in [false, true] {
            let name = Path::new("ROM/0/1.DAT");
            for owner in [&base, &server] {
                fs::create_dir_all(library::game_path(owner))?;
                let mut writer = library::Writer::open(owner)?;
                writer.put(name, &mut &b"common"[..])?;
                writer.commit()?;
            }
            fs::write(
                server.join(".vana-install.json"),
                br#"{"format":"vana-zip-1","build":1,"source":"catseye:main"}"#,
            )?;
            let mut cfg = Config::default();
            let p = preset("CatsEyeXI", distribution::CAT);
            cfg.select_profile(&p, server.join("SquareEnix"));
            let mut picker = Picker::dashboard(&cfg);
            picker.chosen = p;
            let obj = library::Index::open(&library::game_path(&base))?.lookup(name).unwrap();
            let remove = |base_only: bool| {
                picker.review_folder(&cfg, &storage, base_only.then(|| base.clone()))?.delete(&picker.progress)
            };
            remove(base_first)?;
            assert_eq!(fs::read(&obj)?, b"common");
            remove(!base_first)?;
            assert!(!obj.exists());
        }
        fs::remove_dir_all(storage)?;
        Ok(())
    }

    #[test]
    fn removing_a_library_profile_keeps_other_profiles_and_their_dats() -> anyhow::Result<()> {
        let storage = std::env::temp_dir().join(format!("vana-remove-pool-{}", std::process::id()));
        let profiles = storage.join("Game/Vana/Library/profiles");
        let a = profiles.join(distribution::CAT);
        let b = profiles.join("other.example");
        for root in [&a, &b] {
            fs::create_dir_all(root.join("SquareEnix/FINAL FANTASY XI"))?;
            fs::write(
                root.join(".vana-install.json"),
                br#"{"format":"vana-zip-1","build":1,"source":"catseye:main"}"#,
            )?;
            let mut w = library::Writer::open(root)?;
            w.put(Path::new("ROM/0/1.DAT"), &mut b"shared".as_slice())?;
            if root == &a {
                w.put(Path::new("ROM/0/2.DAT"), &mut b"only A".as_slice())?;
            }
            w.commit()?;
        }
        let game = Path::new("SquareEnix/FINAL FANTASY XI");
        let objects: Vec<_> = library::Index::open(&a.join(game))?.objects().collect();
        let mut cfg = Config::default();
        let p = preset("CatsEyeXI", distribution::CAT);
        cfg.select_profile(&p, a.join("SquareEnix"));
        let mut picker = Picker::dashboard(&cfg);
        picker.chosen = p;
        let plan = picker.review_removal(&cfg, &storage)?;
        assert!(!plan.imported);
        plan.delete(&picker.progress)?;
        assert!(!a.exists() && b.exists());
        let transfer = *picker.progress.transfer.lock().unwrap();
        // Two receipts and one exclusive object. Never count the shared DAT.
        assert_eq!((transfer.done, transfer.total), (3, 3));
        assert_eq!(objects.iter().filter(|p| p.exists()).count(), 1);
        assert_eq!(fs::read(library::Index::open(&b.join(game))?.objects().next().unwrap())?, b"shared");
        fs::remove_dir_all(storage)?;
        Ok(())
    }
    #[test]
    fn removing_media_base_warns_its_users_and_keeps_their_profiles() -> anyhow::Result<()> {
        let storage = std::env::temp_dir().join(format!("vana-remove-media-{}", std::process::id()));
        let home = storage.join("Game/Vana");
        let base = home.join("Bases/test");
        let root = home.join("Library/profiles").join(overlay::PHOENIX);
        let game = library::game_path(&root);
        fs::create_dir_all(&game)?;
        fs::create_dir_all(library::game_path(&base).join("mov"))?;
        fs::create_dir_all(library::game_path(&base).join("sound"))?;
        library::Writer::open(&base)?.commit()?;
        library::Writer::open(&root)?.commit()?;
        fs::write(root.join(library::MEDIA_BASE), "test")?;
        fs::write(
            root.join(".vana-install.json"),
            br#"{"format":"vana-zip-1","build":1,"source":"phoenix:era-dats"}"#,
        )?;
        assert!(!horizon::incomplete(&game));
        let mut cfg = Config::default();
        cfg.select_profile(&preset("Phoenix", overlay::PHOENIX), root.join("SquareEnix"));
        let mut picker = Picker::dashboard(&cfg);
        let plan = picker.review_folder(&cfg, &storage, Some(base))?;
        assert_eq!(plan.affected.len(), 1);
        assert_eq!(plan.affected[0].key(), overlay::PHOENIX);
        picker.finish_removal(&mut cfg, plan.delete(&picker.progress)?);
        assert!(game.is_dir() && horizon::incomplete(&game));
        assert!(cfg.server_files_needed.contains(overlay::PHOENIX));
        fs::remove_dir_all(storage)?;
        Ok(())
    }

    #[test]
    fn spare_base_warns_for_direct_links_and_rejects_paths_outside_storage() -> anyhow::Result<()> {
        let storage = std::env::temp_dir().join(format!("vana-spare-base-{}", std::process::id()));
        let dir = storage.join("Game/Vana/Bases").join(distribution::CAT);
        fs::create_dir_all(dir.join("FINAL FANTASY XI"))?;
        let mut cfg = Config::default();
        cfg.select_profile(&preset("Home", "home.example"), dir.clone());
        cfg.select_profile(&preset("Independent", "independent.example"), storage.join("standalone"));
        let mut picker = Picker::dashboard(&cfg);
        let plan = picker.review_folder(&cfg, &storage, Some(dir.clone()))?;
        assert!(plan.spare_base);
        assert_eq!(plan.affected.len(), 1);
        assert_eq!(plan.affected[0].name, "Home");
        assert!(picker.review_folder(&cfg, &storage, Some(storage.clone())).is_err());
        assert!(checked(&storage, &dir.join("../server.catseyexi.com")).is_err());
        picker.removal = Some(plan);
        picker.go(Page::Remove);
        assert!(super::super::tests::screen_text(&mut picker, &cfg).iter().any(|s| s == "Square Enix base"));
        picker.go(Page::Busy);
        picker.progress.report(horizon::Step::Remove, 1, 5, String::new());
        let labels = super::super::tests::screen_text(&mut picker, &cfg);
        assert!(labels.iter().any(|s| s == "Square Enix base"), "{labels:?}");
        assert!(!labels.contains(&picker.chosen.name));
        fs::remove_dir_all(storage)?;
        Ok(())
    }

    #[test]
    fn removal_warns_about_the_actual_base_users_only() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("vana-remove-base-{}", std::process::id()));
        let dir = root.join("my-install");
        let game = dir.join("FINAL FANTASY XI");
        fs::create_dir_all(&game)?;
        for f in ["FTABLE.DAT", "VTABLE.DAT", "FFXiMain.dll"] {
            fs::write(game.join(f), b"base")?;
        }
        let mut cfg = Config { game_dir: dir.clone(), ..Default::default() };
        cfg.select_profile(&preset("Other", "other.example"), root.join("independent"));
        cfg.select_profile(&preset("Local", "local.example"), dir.clone());
        let mut picker = Picker::dashboard(&cfg);
        picker.chosen = picker.retail.clone();
        let plan = picker.review_removal(&cfg, &root)?;
        assert_eq!(plan.target, game);
        assert!(plan.imported);
        assert_eq!(plan.affected.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Retail", "Local"]);
        let mut unlinked = cfg.clone();
        picker.finish_removal(&mut unlinked, vec![picker.retail.clone()]);
        assert!(game.exists());
        assert_eq!(unlinked.server_game_dirs["local.example"], dir);
        assert!(Picker::folder_for(&unlinked, &picker.retail).is_none());
        fs::write(dir.join("keep.txt"), b"unrelated")?;
        let removed = plan.delete(&picker.progress)?;
        assert!(!game.exists() && dir.join("keep.txt").is_file());
        picker.finish_removal(&mut cfg, removed);
        let mut cfg: Config = serde_json::from_slice(&serde_json::to_vec(&cfg)?)?;
        let local = preset("Local", "local.example");
        assert!(matches!(FileState::for_profile(&cfg, &local), FileState::Missing));
        assert!(cfg.enter_server_game_dir().is_err());
        assert!(cfg.server_game_dirs.contains_key("other.example"));
        cfg.select_profile(&local, dir);
        assert!(!cfg.server_files_needed.contains("local.example"));
        fs::remove_dir_all(&root)?;
        Ok(())
    }
}
