//! Each base and profile owns its file tables and DLL. Numbered ROM data uses the
//! object pool. DAT-only profiles also read unmodified media from a managed base.
//! Paths come from the selected install and SHA-256, never from a downloaded manifest.
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

const MANIFEST: &str = ".vana-rom-v1.json";
// A missing index is only valid for a base which has never released loose files.
const INDEXED_BASE: &str = ".vana-base-indexed";
const GAME: &str = "SquareEnix/FINAL FANTASY XI";
pub(crate) const MEDIA_BASE: &str = ".vana-media-base";

/// Only a sibling managed base can supply media. A profile never supplies an
/// absolute path, and an imported game never follows this marker.
pub(crate) fn media_source(game: &Path) -> Result<Option<PathBuf>> {
    let Some(root) = game.ancestors().nth(2).filter(|r| is_profile(r) && game.ends_with(GAME)) else {
        return Ok(None);
    };
    let marker = root.join(MEDIA_BASE);
    let meta = match marker.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(meta.is_file() && meta.len() <= 255, "Invalid media reference");
    let key = fs::read_to_string(marker)?;
    ensure!(
        !key.is_empty()
            && !key.starts_with('.')
            && !key.ends_with('.')
            && key.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
        "Invalid media base name"
    );
    let base = root.ancestors().nth(3).ok_or_else(|| anyhow::anyhow!("Missing library"))?.join("Bases").join(key);
    ensure!(is_base(&base) && pool(root)? == pool(&base)?, "Invalid media base");
    Ok(Some(base))
}

pub(crate) fn media_base(game: &Path) -> Result<Option<PathBuf>> {
    let Some(base) = media_source(game)? else { return Ok(None) };
    let dir = game_path(&base);
    ensure!(has_index(&base) && !dir.is_symlink() && dir.is_dir(), "Missing Square Enix base");
    for name in MEDIA_DIRS {
        let path = dir.join(name);
        ensure!(!path.is_symlink(), "Linked media folder");
        if name == "mov" || name == "sound" {
            ensure!(path.is_dir(), "Missing Square Enix media");
        }
    }
    Ok(Some(base))
}

pub(crate) const MEDIA_DIRS: [&str; 10] =
    ["mov", "sound", "sound2", "sound3", "sound4", "sound5", "sound6", "sound7", "sound8", "sound9"];

/// A partially installed or customised profile can contain just one of the
/// movie and its soundtrack. Resolve each independently.
pub(crate) fn movie_file(game: &Path, name: &str) -> PathBuf {
    let local = game.join("mov").join(name);
    if !local.is_file()
        && let Ok(Some(base)) = media_base(game)
    {
        return game_path(&base).join("mov").join(name);
    }
    local
}

pub(crate) fn is_profile(root: &Path) -> bool {
    root.parent().is_some_and(|p| p.ends_with("Library/profiles"))
}

pub(crate) fn is_base(root: &Path) -> bool {
    root.parent().is_some_and(|p| p.ends_with("Game/Vana/Bases"))
}

pub(crate) fn game_path(root: &Path) -> PathBuf {
    root.join(if is_base(root) { "FINAL FANTASY XI" } else { GAME })
}

pub(crate) fn has_index(root: &Path) -> bool {
    root.join(MANIFEST).is_file()
}

fn key(rom: u8, packed: u16) -> u32 {
    (u32::from(rom) << 16) | u32::from(packed)
}

fn digest_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[derive(Default)]
pub(crate) struct Index {
    pool: PathBuf,
    files: BTreeMap<u32, String>,
}

impl Index {
    pub(crate) fn open(game: &Path) -> Result<Self> {
        let root = if let Some(base) = game.parent().filter(|p| is_base(p) && game.ends_with("FINAL FANTASY XI")) {
            // A base stays readable during its initial extraction and before migration.
            if !base.join(MANIFEST).try_exists()? {
                ensure!(!base.join(INDEXED_BASE).try_exists()?, "Missing Square Enix file index");
                return Ok(Self::default());
            }
            base
        } else if let Some(profile) = game.ancestors().nth(2).filter(|r| is_profile(r) && game.ends_with(GAME)) {
            profile
        } else {
            return Ok(Self::default());
        };
        let path = root.join(MANIFEST);
        ensure!(!path.is_symlink() && path.metadata()?.len() <= 32 << 20, "Invalid library index");
        let files: BTreeMap<u32, String> = serde_json::from_slice(&fs::read(path)?)?;
        ensure!(files.values().all(|s| digest_ok(s)), "Invalid DAT fingerprint");
        Ok(Self { pool: pool(root)?, files })
    }

    fn object(&self, hash: &str) -> PathBuf {
        self.pool.join(&hash[..2]).join(format!("{hash}.DAT"))
    }

    pub(super) fn path(&self, rom: u8, packed: u16) -> Option<PathBuf> {
        self.files.get(&key(rom, packed)).map(|s| self.object(s))
    }
}

fn pool(root: &Path) -> Result<PathBuf> {
    let parent = root.ancestors().nth(2).unwrap();
    let library = if is_base(root) { parent.join("Library") } else { parent.to_owned() };
    let pool = library.join("objects");
    ensure!(
        root.ancestors().take(3).all(|p| !p.is_symlink()) && !library.is_symlink() && !pool.is_symlink(),
        "Linked library directory"
    );
    Ok(pool)
}

/// Only reclaim objects released by this operation. Include unlisted installs
/// and fail closed when another owner's index cannot be inspected.
pub(crate) fn exclusive_objects(root: &Path, mut candidates: HashSet<PathBuf>) -> Result<HashSet<PathBuf>> {
    if candidates.is_empty() {
        return Ok(candidates);
    }
    let pool = pool(root)?;
    let home = pool.ancestors().nth(2).unwrap();
    for folder in [home.join("Library/profiles"), home.join("Bases")] {
        ensure!(!folder.is_symlink(), "Linked installation directory");
        if !folder.try_exists()? {
            continue;
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            ensure!(!kind.is_symlink(), "Linked installation");
            if !kind.is_dir() || path == root {
                continue;
            }
            for path in Index::open(&game_path(&path))?.objects() {
                candidates.remove(&path);
            }
            if candidates.is_empty() {
                return Ok(candidates);
            }
        }
    }
    Ok(candidates)
}

pub(crate) use write::*;

mod base;
pub(crate) use base::{needs_pooling, pool_base};

mod write {
    use super::*;
    use ring::digest::{Context, SHA256};
    use std::io::{self, Read, Seek, Write};

    pub(crate) const BUFFERED_DAT: u64 = 1024 * 1024;

    /// Only canonical paths address the numbered records. File tables stay local.
    fn number(path: &Path) -> Option<u32> {
        let mut it = path.iter();
        let suffix = it.next()?.to_str()?.strip_prefix("ROM")?;
        let rom: u8 = if suffix.is_empty() { 1 } else { suffix.parse().ok()? };
        let dir = it.next()?.to_str()?;
        let file = it.next()?.to_str()?.strip_suffix(".DAT")?;
        let d: u16 = dir.parse().ok()?;
        let f: u16 = file.parse().ok()?;
        if it.next().is_some()
            || !(1..=crate::dat::MAX_ROM).contains(&rom)
            || d >= 512
            || f >= 128
            || (!suffix.is_empty() && (rom == 1 || suffix != rom.to_string()))
            || dir != d.to_string()
            || file != f.to_string()
        {
            return None;
        }
        Some(key(rom, d << 7 | f))
    }

    pub(crate) fn numbered(path: &Path) -> bool {
        number(path).is_some()
    }

    fn copy_hash(input: &mut impl Read, mut output: impl Write) -> Result<String> {
        let mut digest = Context::new(&SHA256);
        let mut buf = [0; 64 * 1024];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            digest.update(&buf[..n]);
            output.write_all(&buf[..n])?;
        }
        output.flush()?;
        Ok(hex::encode(digest.finish()))
    }

    impl Index {
        /// Local storage accounting uses the same paths as the DAT resolver.
        pub(crate) fn objects(&self) -> impl Iterator<Item = PathBuf> + '_ {
            self.files.values().map(|hash| self.object(hash))
        }

        // Check directory entries once per bucket. Avoid opening and hashing
        // tens of thousands of Android files on every launch.
        pub(crate) fn missing_hashes(&self) -> Result<std::collections::HashSet<String>> {
            let mut missing = std::collections::HashSet::new();
            let mut buckets = BTreeMap::<&str, std::collections::HashSet<&str>>::new();
            for hash in self.files.values() {
                buckets.entry(&hash[..2]).or_default().insert(hash);
            }
            for (prefix, mut wanted) in buckets {
                let bucket = self.pool.join(prefix);
                ensure!(!bucket.is_symlink(), "Linked library bucket");
                if bucket.try_exists()? {
                    for entry in fs::read_dir(bucket)? {
                        let entry = entry?;
                        let name = entry.file_name();
                        if let Some(hash) = name.to_str().and_then(|s| s.strip_suffix(".DAT"))
                            && wanted.contains(hash)
                            && entry.file_type()?.is_file()
                        {
                            wanted.remove(hash);
                        }
                    }
                }
                missing.extend(wanted.into_iter().map(str::to_owned));
            }
            Ok(missing)
        }

        pub(crate) fn lookup(&self, relative: &Path) -> Option<PathBuf> {
            if self.files.is_empty() {
                return None;
            }
            self.files.get(&number(relative)?).map(|s| self.object(s))
        }
    }

    /// The existing installer keeps the profile pending until validation succeeds.
    /// An open reader keeps its old index, including across a subsequent update.
    pub(crate) struct Writer {
        root: PathBuf,
        index: Index,
        buffer: Vec<u8>,
        replaced: HashSet<String>,
    }

    impl Writer {
        pub(crate) fn open(root: &Path) -> Result<Self> {
            let index = if !is_profile(root) && !is_base(root) {
                Index::default()
            } else if root.join(MANIFEST).try_exists()? || (is_base(root) && root.join(INDEXED_BASE).try_exists()?) {
                Index::open(&game_path(root))?
            } else {
                Index { pool: pool(root)?, ..Default::default() }
            };
            Ok(Self { root: root.to_owned(), index, buffer: Vec::new(), replaced: HashSet::new() })
        }

        fn assign(&mut self, id: u32, hash: String) {
            if self.index.files.get(&id) != Some(&hash)
                && let Some(old) = self.index.files.insert(id, hash)
            {
                self.replaced.insert(old);
            }
        }

        /// Snapshot the managed base's object references. Neither index depends
        /// on the other's lifetime or on a private server's resource tables.
        pub(crate) fn inherit_base(&mut self, base: &Path) -> Result<()> {
            ensure!(is_profile(&self.root) && is_base(base) && !needs_pooling(base), "Expected an indexed base");
            let src = Index::open(&game_path(base))?;
            ensure!(!src.files.is_empty() && src.pool == self.index.pool, "Missing shared game files");
            self.replaced.extend(std::mem::replace(&mut self.index, src).files.into_values());
            Ok(())
        }

        pub(crate) fn lookup(&self, rel: &Path) -> Option<PathBuf> {
            self.index.lookup(rel)
        }

        /// A missing object may have several ROM paths. Try each until one
        /// restores the exact bytes. The profile's index never changes.
        pub(crate) fn missing_paths(&self) -> Result<Vec<PathBuf>> {
            let missing = self.index.missing_hashes()?;
            let mut paths = Vec::new();
            for (&id, hash) in &self.index.files {
                if missing.contains(hash) {
                    let rom = id >> 16;
                    let packed = id as u16;
                    let dir = if rom == 1 { "ROM".to_owned() } else { format!("ROM{rom}") };
                    paths
                        .push(PathBuf::from(dir).join((packed >> 7).to_string()).join(format!("{}.DAT", packed & 127)));
                }
            }
            Ok(paths)
        }

        pub(crate) fn restore(&mut self, rel: &Path, input: &mut fs::File) -> Result<bool> {
            let Some(id) = number(rel) else { return Ok(false) };
            let Some(expected) = self.index.files.get(&id) else { return Ok(false) };
            let part = self.staging_file()?;
            let actual = copy_hash(input, fs::File::create(&part)?)?;
            if &actual != expected {
                fs::remove_file(&part)?;
                return Ok(false);
            }
            self.publish(id, &actual, Some(&part))?;
            Ok(true)
        }

        /// Relink a verified object when the provider supplies its full digest.
        /// An interrupted profile's own index is not proof of the file contents.
        pub(crate) fn reuse_cached(&mut self, rel: &Path, hash: &str) -> Result<bool> {
            ensure!(digest_ok(hash) && !self.index.pool.as_os_str().is_empty(), "Invalid library reference");
            let path = self.index.object(hash);
            ensure!(!path.is_symlink() && !path.parent().unwrap().is_symlink(), "Linked shared DAT");
            if !path.try_exists()? || !path.is_file() || copy_hash(&mut fs::File::open(&path)?, io::sink())? != hash {
                return Ok(false);
            }
            self.reuse(rel, &path, hash.to_owned())
        }

        /// The downloader hashed this file while checking the provider's tag. A file
        /// already in this pool needs only a reference, with no second read or write.
        pub(crate) fn reuse(&mut self, rel: &Path, path: &Path, hash: String) -> Result<bool> {
            let Some(id) = number(rel).filter(|_| !self.index.pool.as_os_str().is_empty()) else { return Ok(false) };
            ensure!(digest_ok(&hash), "Invalid DAT fingerprint");
            if path != self.index.object(&hash) {
                return Ok(false);
            }
            ensure!(!path.is_symlink() && !path.parent().unwrap().is_symlink(), "Linked shared DAT");
            self.assign(id, hash);
            Ok(true)
        }

        pub(crate) fn forget(&mut self, rel: &Path) {
            if let Some(id) = number(rel) {
                self.replaced.extend(self.index.files.remove(&id));
            }
        }

        /// A complete server list supersedes earlier entries, unlike an incremental ZIP.
        pub(crate) fn retain<'a>(&mut self, paths: impl Iterator<Item = &'a Path>) {
            if self.index.files.is_empty() {
                return;
            }
            let keys: std::collections::HashSet<_> = paths.filter_map(number).collect();
            self.index.files.retain(|id, hash| {
                if keys.contains(id) {
                    return true;
                }
                self.replaced.insert(hash.clone());
                false
            });
        }

        /// Take a verified staging file. Never overwrite a shared file in place.
        pub(crate) fn adopt(&mut self, rel: &Path, part: &Path, hash: &str) -> Result<bool> {
            let Some(id) = number(rel).filter(|_| !self.index.pool.as_os_str().is_empty()) else { return Ok(false) };
            ensure!(digest_ok(hash), "Invalid DAT fingerprint");
            self.publish(id, hash, Some(part))?;
            Ok(true)
        }

        /// Small entries stay in memory until we know they need a new object.
        /// Large entries and downloads have already been staged on disk.
        fn publish(&mut self, id: u32, hash: &str, staged: Option<&Path>) -> Result<()> {
            let dest = self.index.object(hash);
            let bucket = dest.parent().unwrap();
            ensure!(!bucket.is_symlink() && !dest.is_symlink(), "Linked library object");
            let valid_existing = dest.try_exists()? && copy_hash(&mut fs::File::open(&dest)?, io::sink())? == hash;
            if valid_existing {
                if let Some(part) = staged {
                    fs::remove_file(part)?;
                }
            } else {
                fs::create_dir_all(bucket)?;
                if let Some(part) = staged {
                    fs::OpenOptions::new().write(true).open(part)?.sync_all()?;
                    fs::rename(part, &dest)?;
                } else {
                    let part = self.staging_file()?;
                    let mut f = fs::File::create(&part)?;
                    io::Write::write_all(&mut f, &self.buffer)?;
                    f.sync_all()?;
                    fs::rename(part, &dest)?;
                }
            }
            self.assign(id, hash.to_owned());
            Ok(())
        }

        fn staging_file(&self) -> Result<PathBuf> {
            let part = self.root.join(".vana-object.tmp");
            ensure!(!part.is_symlink(), "Linked library staging file");
            Ok(part)
        }

        // Unlike a network stream the base can be rewound. Check large
        // duplicates without first writing a multi-megabyte temporary copy.
        pub(crate) fn import_file(&mut self, rel: &Path, file: &mut fs::File, len: u64) -> Result<()> {
            if len > BUFFERED_DAT {
                let hash = copy_hash(file, io::sink())?;
                let object = self.index.object(&hash);
                if object.try_exists()? && copy_hash(&mut fs::File::open(&object)?, io::sink())? == hash {
                    ensure!(self.reuse(rel, &object, hash.clone())?, "Invalid base reference");
                    return Ok(());
                }
                file.rewind()?;
            }
            ensure!(self.put(rel, file)?, "Unexpected base file");
            Ok(())
        }

        pub(crate) fn put(&mut self, rel: &Path, input: &mut impl Read) -> Result<bool> {
            let Some(id) = number(rel).filter(|_| !self.index.pool.as_os_str().is_empty()) else { return Ok(false) };
            self.buffer.clear();
            input.take(BUFFERED_DAT + 1).read_to_end(&mut self.buffer)?;
            if self.buffer.len() as u64 <= BUFFERED_DAT {
                let hash = hex::encode(ring::digest::digest(&SHA256, &self.buffer));
                self.publish(id, &hash, None)?;
            } else {
                let part = self.staging_file()?;
                let mut stream = self.buffer.as_slice().chain(input);
                let hash = copy_hash(&mut stream, fs::File::create(&part)?)?;
                self.publish(id, &hash, Some(&part))?;
            }
            Ok(true)
        }

        /// Run once after an install/update, never between extraction passes.
        pub(crate) fn finish(mut self) -> Result<()> {
            self.commit()?;
            if self.replaced.is_empty() {
                return Ok(());
            }
            for hash in self.index.files.values() {
                self.replaced.remove(hash);
            }
            let candidates = self.replaced.iter().map(|h| self.index.object(h)).collect();
            if let Ok(objects) = exclusive_objects(&self.root, candidates) {
                for object in objects {
                    if !object.is_symlink() && !object.parent().unwrap().is_symlink() {
                        let _ = fs::remove_file(object);
                    }
                }
            }
            Ok(())
        }

        pub(crate) fn commit(&self) -> Result<()> {
            if self.index.pool.as_os_str().is_empty() {
                return Ok(());
            }
            let part = self.root.join(".vana-rom.tmp");
            ensure!(!part.is_symlink(), "Linked index staging file");
            let mut output = io::BufWriter::new(fs::File::create(&part)?);
            serde_json::to_writer(&mut output, &self.index.files)?;
            output.flush()?;
            output.get_ref().sync_all()?;
            drop(output);
            fs::rename(part, self.root.join(MANIFEST))?;
            if is_base(&self.root) && !self.root.join(INDEXED_BASE).try_exists()? {
                fs::File::create_new(self.root.join(INDEXED_BASE))?.sync_all()?;
            }
            Ok(())
        }
    }
}
