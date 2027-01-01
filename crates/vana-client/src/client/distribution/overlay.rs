//! Fixed DAT releases share the base ROM objects and media. The DLL and file
//! tables stay profile-local.
use super::*;
use crate::dat::library;

pub(in crate::client) const PHOENIX: &str = "play.phoenix-xi.com";
pub(in crate::client) const SUPERNOVA: &str = "login.supernovaffxi.com";

pub(in crate::client) struct Pack {
    host: &'static str,
    pub(in crate::client) source: &'static str,
    url: &'static str,
    prefix: &'static str,
    bytes: u64,
    sha: &'static str,
    // sha256sum records for the numbered DATs in this exact pinned release.
    objects: &'static str,
    files: u64,
    range: Option<&'static str>,
}

pub(in crate::client) fn preset(key: &str) -> Option<&'static Pack> {
    match key {
        PHOENIX => Some(&Pack {
            host: PHOENIX,
            source: "phoenix:era-dats",
            url: "https://codeload.github.com/phoenixffxi/Era-DATs/zip/a7668b90698688a96ddfef9b53d58a5568a5d955",
            prefix: "Era-DATs-a7668b90698688a96ddfef9b53d58a5568a5d955/",
            bytes: 105_828_816,
            sha: "54461a386887132883373342eb8fcec56954d5cbe7b22f0ba33349d1004e0358",
            files: 159,
            objects: include_str!("overlay/phoenix.sha256"),
            range: None,
        }),
        // The first seven local file records are the entire DAT portion.
        // Reject a changed archive or a server ignoring Range.
        SUPERNOVA => Some(&Pack {
            host: SUPERNOVA,
            source: "supernova:dats",
            url: "https://dl.dropboxusercontent.com/s/bh1b6tsdh2l9gpc/supernova-dats.zip",
            prefix: "supernova-dats/",
            bytes: 16_595,
            sha: "1fefe553642741f48be44333db7e8a06941ef47f7718e9f86d367b65359773cc",
            files: 7,
            objects: include_str!("overlay/supernova.sha256"),
            range: Some("bytes 0-16594/11852293"),
        }),
        _ => None,
    }
}

impl Pack {
    fn fetch(&self, file: &Path, p: &Progress) -> Result<()> {
        p.check()?;
        p.report(Step::Archive, 0, self.bytes, "Downloading server DATs".into());
        let mut req = horizon::agent().get(self.url).header("Accept-Encoding", "identity");
        if self.range.is_some() {
            req = req.header("Range", format!("bytes=0-{}", self.bytes - 1));
        }
        let mut response = req.call()?;
        ensure!(
            response.status().as_u16() == if self.range.is_some() { 206 } else { 200 }
                && response.headers().get("content-range").and_then(|v| v.to_str().ok()) == self.range,
            "Server DAT package has changed. Check the setup guide."
        );
        let mut input = response.body_mut().as_reader().take(self.bytes + 1);
        let mut dest = fs::File::create(file)?;
        let mut buf = vec![0; 256 * 1024];
        let mut done = 0;
        loop {
            p.check()?;
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            done += n as u64;
            dest.write_all(&buf[..n])?;
            p.report(Step::Archive, done, self.bytes, "Downloading server DATs".into());
        }
        ensure!(done == self.bytes, "Server DAT download changed or was interrupted");
        Ok(())
    }

    fn verify(&self, file: &Path, p: &Progress) -> Result<()> {
        let mut input = fs::File::open(file)?;
        ensure!(input.metadata()?.len() == self.bytes, "Unexpected server DAT package size");
        let mut hash = digest::Context::new(&SHA256);
        let mut buf = vec![0; 256 * 1024];
        loop {
            p.check()?;
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        ensure!(hex::encode(hash.finish()) == self.sha, "Server DAT checksum changed. Check the setup guide.");
        Ok(())
    }

    fn reuse_objects(&self, writer: &mut Writer, p: &Progress) -> Result<bool> {
        let mut seen = HashSet::new();
        for record in self.objects.lines() {
            p.check()?;
            let (hash, name) = record.split_once("  ").context("Invalid server DAT list")?;
            let rel = Path::new(name);
            ensure!(library::numbered(rel) && seen.insert(rel), "Unexpected or duplicate DAT");
            if !writer.reuse_cached(rel, hash)? {
                return Ok(false);
            }
        }
        ensure!(seen.len() as u64 == self.files, "Incomplete server DAT list");
        Ok(true)
    }

    fn apply(&self, root: &Path, base: &Path, file: &Path, p: &Progress) -> Result<()> {
        p.report(Step::Archive, 0, 0, "Checking saved server DATs".into());
        let mut writer = Writer::open(root)?;
        writer.inherit_base(base)?;
        // SJ59 removed the package before final validation. Only reuse bytes
        // verified against the pinned release, on top of a clean base index.
        let reused = !file.try_exists()? && library::has_index(root) && self.reuse_objects(&mut writer, p)?;
        if !reused && self.verify(file, p).is_err() {
            p.check()?;
            self.fetch(file, p)?;
            self.verify(file, p)?;
        }
        p.report(Step::Compare, 0, 0, "Connecting shared game files".into());
        let name = base.file_name().and_then(|s| s.to_str()).context("Invalid base folder")?;
        horizon::atomic(root, Path::new(library::MEDIA_BASE), &mut name.as_bytes())?;
        ensure!(library::media_base(&library::game_path(root))?.as_deref() == Some(base), "Wrong media base");
        copy_tables(root, &library::game_path(base), Path::new(""), p)?;
        if reused {
            p.report(Step::Extract, self.files, self.files, "Reused saved server DATs".into());
        } else {
            self.extract(file, &mut writer, p)?;
        }
        p.report(Step::Validate, 0, 0, "Checking game files".into());
        ensure!(writer.missing_paths()?.is_empty(), "Shared game files are missing. Repair the Square Enix base.");
        p.check()?;
        writer.finish()
    }

    fn extract(&self, file: &Path, writer: &mut Writer, p: &Progress) -> Result<()> {
        p.report(Step::Extract, 0, self.files, "Applying server DATs".into());
        let mut input = io::BufReader::new(fs::File::open(file)?);
        let mut seen = HashSet::new();
        // Both pinned packages use sized local records. The range ends
        // exactly at the last DAT, before the rest of the ZIP.
        while (seen.len() as u64) < self.files {
            p.check()?;
            let mut entry = zip::read::read_zipfile_from_stream(&mut input)?.context("Incomplete DAT package")?;
            let raw = entry.name()?;
            if entry.is_dir() || !raw.ends_with(".DAT") {
                continue;
            }
            let name = raw.strip_prefix(self.prefix).context("Unexpected DAT path")?;
            let path = PathBuf::from(name);
            ensure!(library::numbered(&path) && seen.insert(path.clone()), "Unexpected or duplicate DAT");
            ensure!(writer.put(&path, &mut entry)?, "Cannot share server DAT");
            p.report(Step::Extract, seen.len() as u64, self.files, "Applying server DATs".into());
        }
        Ok(())
    }

    pub(in crate::client) fn install(&self, root: &Path, base: &Path, p: &Progress) -> Result<PathBuf> {
        let file = horizon::checked(root, Path::new(".downloads/server-dats.zip"))?;
        let dir = horizon::managed_install(root, self.host, self.source, self.sha, || {
            fs::create_dir_all(file.parent().unwrap())?;
            self.apply(root, base, &file, p)
        })?;
        // managed_install validates the active DLL and commits the ready marker.
        // Failed attempts need their verified package for the next retry.
        p.report(Step::Cleanup, 0, 0, "Cleaning up".into());
        if let Err(error) = fs::remove_file(file)
            && error.kind() != io::ErrorKind::NotFound
        {
            log::warn!("Could not remove the cached DAT package: {error}");
        }
        Ok(dir)
    }
}

// Use the existing game asset allow-list. Never import settings, executables,
// user directories or another server's modifications. Skip pooled ROM trees.
fn copy_tables(root: &Path, game: &Path, dir: &Path, p: &Progress) -> Result<()> {
    if dir.as_os_str().is_empty() {
        // The patcher keeps the current DLL below vana-client/ and leaves
        // the original Windows installation alone. Follow the runtime lookup.
        p.check()?;
        let active = crate::dat::ffximain(game);
        let source = horizon::checked(game, active.strip_prefix(game)?)?;
        let target = crate::dat::ffximain(&library::game_path(root));
        horizon::atomic(root, target.strip_prefix(root)?, &mut fs::File::open(source)?)?;
    }
    for item in fs::read_dir(horizon::checked(game, dir)?)? {
        p.check()?;
        let item = item?;
        let rel = dir.join(item.file_name());
        let kind = item.file_type()?;
        let lower = item.file_name().to_string_lossy().to_ascii_lowercase();
        if kind.is_dir() {
            if dir.as_os_str().is_empty() && lower.starts_with("rom") {
                copy_tables(root, game, &rel, p)?;
            }
        } else if kind.is_file()
            && lower != "ffximain.dll"
            && !library::numbered(&rel)
            && let Some(Ok(Some(name))) = rel.to_str().map(asset_path)
        {
            horizon::atomic(root, &Path::new(FFXI).join(name), &mut fs::File::open(item.path())?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_tables_use_the_active_base_dll_even_after_a_failed_install() -> Result<()> {
        let home = std::env::temp_dir().join(format!("vana-overlay-dll-{}", std::process::id()));
        let game = home.join("stock");
        let root = home.join("profile");
        let dest = library::game_path(&root);
        fs::create_dir_all(game.join("vana-client"))?;
        fs::create_dir_all(&dest)?;
        fs::write(game.join("FFXiMain.dll"), b"original")?;
        fs::write(dest.join("FFXiMain.dll"), b"previous")?;
        let p = Progress::default();
        copy_tables(&root, &game, Path::new(""), &p)?;
        assert_eq!(fs::read(crate::dat::ffximain(&dest))?, b"original");
        fs::write(crate::dat::own_ffximain(&game), b"updated")?;
        copy_tables(&root, &game, Path::new(""), &p)?;
        assert_eq!(fs::read(crate::dat::ffximain(&dest))?, b"updated");
        assert_eq!(fs::read(game.join("FFXiMain.dll"))?, b"original");
        fs::remove_file(game.join("FFXiMain.dll"))?;
        fs::write(crate::dat::own_ffximain(&game), b"updated again")?;
        copy_tables(&root, &game, Path::new(""), &p)?;
        assert_eq!(fs::read(crate::dat::ffximain(&dest))?, b"updated again");
        fs::remove_dir_all(home)?;
        Ok(())
    }

    #[test]
    fn dat_packs_are_pinned_to_the_default_connection_and_exact_bytes() {
        assert!(preset("login.supernovaffxi.com:9999").is_none());
        let p = Progress::default();
        for host in [PHOENIX, SUPERNOVA] {
            let pack = preset(host).unwrap();
            assert_eq!(host, pack.host);
            assert!(pack.verify(Path::new("Cargo.toml"), &p).is_err());
            let names: HashSet<_> = pack
                .objects
                .lines()
                .map(|record| {
                    let (hash, name) = record.split_once("  ").unwrap();
                    assert_eq!(hex::decode(hash).unwrap().len(), 32);
                    assert!(library::numbered(Path::new(name)));
                    name
                })
                .collect();
            assert_eq!(names.len() as u64, pack.files);
        }
    }

    #[test]
    fn local_recovery_requires_real_matching_objects() -> Result<()> {
        let temp = std::env::temp_dir().join(format!("vana-overlay-cache-{}", std::process::id()));
        let root = temp.join("Game/Vana/Library/profiles/test");
        fs::create_dir_all(&root)?;
        let mut writer = Writer::open(&root)?;
        let name = Path::new("ROM/0/2.DAT");
        let hash = hex::encode(digest::digest(&SHA256, b"fixture"));
        assert!(!writer.reuse_cached(name, &hash)?);
        assert!(writer.put(name, &mut b"fixture".as_slice())?);
        let object = writer.lookup(name).unwrap();
        let mut recovery = Writer::open(&root)?;
        assert!(recovery.reuse_cached(name, &hash)?);
        assert_eq!(recovery.lookup(name).unwrap(), object);
        fs::write(object, b"damaged")?;
        assert!(!recovery.reuse_cached(name, &hash)?);
        fs::remove_dir_all(temp)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires local publisher archives and the original and patched base tables"]
    fn publisher_install_validates_before_cleanup_and_recovers() -> Result<()> {
        let inputs = PathBuf::from(std::env::var("VANA_TEST_OVERLAYS")?);
        let observed = inputs.join("observed");
        let temp = std::env::temp_dir().join(format!("vana-packs-{}", std::process::id()));
        let home = temp.join("Game/Vana");
        let base = home.join("Bases/test");
        let game = library::game_path(&base);
        for dir in ["sound", "mov", "vana-client", "ROM/0"] {
            fs::create_dir_all(game.join(dir))?;
        }
        for name in ["FFXiMain.dll", "VTABLE.DAT", "FTABLE.DAT"] {
            fs::copy(observed.join(name), game.join(name))?;
        }
        fs::write(game.join("ROM/0/1.DAT"), b"stock")?;
        library::pool_base(&base, |_, _| Ok(()))?;
        for (host, file) in [(PHOENIX, "phoenix.zip"), (SUPERNOVA, "nova-dats.bin")] {
            let pack = preset(host).unwrap();
            let root = home.join("Library/profiles").join(host);
            let archive = root.join(".downloads/server-dats.zip");
            let dir = root.join("SquareEnix");
            let target = library::game_path(&root);
            // Reproduce SJ59's interrupted state with a valid cached package.
            fs::create_dir_all(archive.parent().unwrap())?;
            fs::write(
                root.join(".vana-install.json"),
                serde_json::to_vec(&serde_json::json!({
                    "format":"vana-zip-1", "source":pack.source, "server":host, "build":0, "pending":1
                }))?,
            )?;
            fs::copy(inputs.join(file), &archive)?;
            let progress = Progress::default();
            let error = pack.install(&root, &base, &progress).unwrap_err();
            ensure!(error.to_string().contains("command"), "{error}");
            ensure!(horizon::pending(&dir));
            let interrupted = fs::read(root.join(".vana-install.json"))?;
            ensure!(archive.is_file(), "Lost a verified archive on validation failure");
            ensure!(progress.transfer.lock().unwrap().step == Step::Validate);
            fs::copy(crate::dat::own_ffximain(&observed), crate::dat::own_ffximain(&game))?;
            ensure!(pack.install(&root, &base, &Progress::default())? == dir);
            ensure!(!archive.exists() && !horizon::incomplete(&target));
            ensure!(horizon::installed_revision(&root, host, pack.source)?.as_deref() == Some(pack.sha));
            ensure!(fs::read(crate::dat::ffximain(&target))? == fs::read(crate::dat::own_ffximain(&observed))?);
            let extracted = Index::open(&target)?;
            for line in pack.objects.lines() {
                let (hash, name) = line.split_once("  ").unwrap();
                let file = extracted.lookup(Path::new(name)).context("Missing DAT from the pinned release")?;
                ensure!(file.file_stem().and_then(|v| v.to_str()) == Some(hash), "Unexpected DAT {name}");
            }
            // SJ59 had already removed the archive when the final check failed.
            // A valid set of objects must suffice even with no network available.
            fs::write(root.join(".vana-install.json"), interrupted)?;
            fs::copy(game.join("FFXiMain.dll"), target.join("FFXiMain.dll"))?;
            let offline = Pack { url: "offline", ..*pack };
            ensure!(offline.install(&root, &base, &Progress::default())? == dir);
            ensure!(!horizon::incomplete(&target));
            ensure!(fs::read(crate::dat::ffximain(&target))? == fs::read(crate::dat::own_ffximain(&observed))?);
            fs::remove_file(crate::dat::own_ffximain(&game))?;
        }
        fs::remove_dir_all(temp)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires local publisher archives"]
    fn publisher_archives_share_the_base_and_keep_overrides_separate() -> Result<()> {
        let source = PathBuf::from(std::env::var("VANA_TEST_OVERLAYS")?);
        let home = source.join(format!("test-{}", std::process::id())).join("Game/Vana");
        let base = home.join("Bases/test");
        let game = library::game_path(&base);
        fs::create_dir_all(game.join("ROM3/3"))?;
        fs::create_dir_all(game.join("sound/win/se/se000"))?;
        fs::create_dir_all(game.join("sound2/win/music/data"))?;
        fs::create_dir_all(game.join("mov"))?;
        let media = ["sound/win/se/se000/se000001.spw", "sound2/win/music/data/music001.bgw", "mov/mov999.pmv"];
        for path in media {
            fs::write(game.join(path), b"base fixture")?;
        }
        fs::write(game.join("ROM3/3/21.DAT"), b"original")?;
        fs::write(game.join("ROM3/3/111.DAT"), b"unchanged")?;
        fs::write(game.join("ROM3/FTABLE3.DAT"), b"table")?;
        fs::write(game.join("FFXiMain.dll"), b"client")?;
        fs::write(game.join("private.txt"), b"private")?;
        library::pool_base(&base, |_, _| Ok(()))?;
        let shared = Path::new("ROM3/3/111.DAT");
        let changed = Path::new("ROM3/3/21.DAT");
        let original = Index::open(&game)?;
        let mut paths = HashSet::new();
        for (host, file) in [(PHOENIX, "phoenix.zip"), (SUPERNOVA, "nova-dats.bin")] {
            let root = home.join("Library/profiles").join(host);
            fs::create_dir_all(&root)?;
            let pack = preset(host).unwrap();
            pack.verify(&source.join(file), &Progress::default())?;
            pack.apply(&root, &base, &source.join(file), &Progress::default())?;
            let target = library::game_path(&root);
            let idx = Index::open(&target)?;
            ensure!(idx.lookup(shared) == original.lookup(shared) && idx.lookup(shared).is_some());
            let own = idx.lookup(changed).context("Missing override")?;
            ensure!(own.is_file() && own != original.lookup(changed).unwrap() && paths.insert(own));
            ensure!(fs::read(target.join("ROM3/FTABLE3.DAT"))? == b"table");
            ensure!(fs::read(target.join("FFXiMain.dll"))? == b"client");
            ensure!(!target.join("private.txt").exists());
            for path in media {
                ensure!(!target.join(path).exists(), "Copied shared media {path}");
            }
            ensure!(fs::read_to_string(root.join(".vana-media-base"))? == "test");
        }
        ensure!(fs::read(original.lookup(changed).unwrap())? == b"original");
        fs::remove_dir_all(home)?;
        Ok(())
    }
}
