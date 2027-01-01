//! Shared mobile game-file pipeline. The launcher lists are data, never instructions to execute.
use super::horizon::{self, Progress};
use crate::dat::library::{Index, Writer};
use anyhow::{Context, Result, bail, ensure};
use ring::digest::{self, SHA1_FOR_LEGACY_USE_ONLY, SHA256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

pub(super) mod overlay;
mod transport;
static CLIENT: LazyLock<transport::Client> = LazyLock::new(transport::Client::new);

use super::horizon::Step;
pub(super) const CAT: &str = crate::config::CATSEYE;
const ORIGIN: &str = "https://launcher.catseyexi.com";
const PARALLEL: usize = 4;
const BASE_THRESHOLD: usize = 4096;
const FFXI: &str = "SquareEnix/FINAL FANTASY XI";

#[derive(Debug)]
struct Asset {
    url: String,
    tag: String,
    verified: bool,
}
type Assets = BTreeMap<String, Asset>;

// Only the effective paths and provider tags identify the installed content.
// Download URLs include timestamps and change even when the files do not.
const FILE_LIST: &str = ".vana-catseye-files-v1.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct InstalledFiles {
    revision: String,
    tags: BTreeMap<String, String>,
}

impl InstalledFiles {
    fn load(root: &Path, revision: &str) -> Option<Self> {
        let path = horizon::checked(root, Path::new(FILE_LIST)).ok()?;
        let meta = path.metadata().ok()?;
        if !meta.is_file() || meta.len() > 32 << 20 {
            return None;
        }
        let list: Self = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        (list.revision == revision).then_some(list)
    }

    fn save(root: &Path, revision: &str, assets: Assets) {
        let tags = assets.into_iter().map(|(name, asset)| (name, asset.tag)).collect();
        let list = Self { revision: revision.to_owned(), tags };
        // This is a cache. A failed write costs a comparison, never a playable install.
        if let Err(e) = serde_json::to_vec(&list)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| horizon::atomic(root, Path::new(FILE_LIST), &mut bytes.as_slice()))
        {
            log::warn!("Could not cache the CatsEyeXI file list: {e}");
        }
    }
}

struct Plan {
    layers: [Layer; 3],
    workers: usize,
}

struct Layer {
    group: &'static str,
    folder: &'static str,
    prefix: &'static str,
    updated: u64,
}

impl Layer {
    fn new(group: &'static str, updated: u64) -> Result<Self> {
        let (folder, prefix) = match group {
            "game" => ("Game", "FINAL FANTASY XI/"),
            "ashita" => ("Ashita", "polplugins/DATs/catseyexi/"),
            "cexi-ui" => ("cexi-ui", ""),
            _ => bail!("Unknown download group"),
        };
        Ok(Self { group, folder, prefix, updated })
    }

    fn manifest_url(&self) -> String {
        format!("{ORIGIN}/launcher/build_main_{}.gz?v={}", self.group, self.updated)
    }
}

impl Plan {
    /// Read one revision per layer. The feed cannot change the origin, paths or overlay order.
    fn parse(bytes: &[u8]) -> Result<Self> {
        let config: serde_json::Value = serde_json::from_slice(bytes)?;
        let builds = config["builds"].as_array().context("Missing CatsEyeXI builds")?;
        let workers =
            config["r2_concurrency"].as_u64().context("Missing download limit")?.min(PARALLEL as u64) as usize;
        ensure!(workers > 0, "CatsEyeXI downloads are paused");
        let layer = |name: &'static str| -> Result<Layer> {
            let mut matches = builds.iter().filter(|b| b["tag"] == "main" && b["name"] == name);
            let build = matches.next().with_context(|| format!("Missing CatsEyeXI {name} build"))?;
            ensure!(matches.next().is_none(), "Duplicate CatsEyeXI {name} build");
            // The feed also serialises whole Unix seconds as floating point numbers.
            let stamp = build["updated"].as_f64().context("Missing update time")?;
            ensure!(stamp.fract() == 0.0 && (1.0..=9_007_199_254_740_991.0).contains(&stamp), "Invalid update time");
            let layer = Layer::new(name, stamp as u64)?;
            let folder = build["folder"].as_str().context("Missing CatsEyeXI folder")?.replace('\\', "/");
            ensure!(folder == format!("builds/main/{}", layer.folder), "Unexpected {name} folder");
            Ok(layer)
        };
        Ok(Self { layers: [layer("game")?, layer("ashita")?, layer("cexi-ui")?], workers })
    }
}

/// Normalize FFXI's mixed case names for Android's case-sensitive filesystems.
/// Restrict the provider to numbered resources, the resource DLL, sound, and movies.
fn asset_path(raw: &str) -> Result<Option<String>> {
    let path = raw.replace('\\', "/");
    ensure!(
        path.len() <= 240
            && path.split('/').all(|c| !matches!(c, "" | "." | "..")
                && c.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.- ".contains(&b))),
        "Unsafe game asset path"
    );
    let lower = path.to_ascii_lowercase();
    let parts: Vec<_> = lower.split('/').collect();
    let number = |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    let good = match parts.as_slice() {
        ["ffximain.dll"] => return Ok(Some("FFXiMain.dll".into())),
        ["ftable.dat" | "vtable.dat"] => return Ok(Some(lower.to_ascii_uppercase())),
        [dir, rest @ ..] if dir.starts_with("rom") => {
            let n = &dir[3..];
            ensure!(n.is_empty() || number(n), "Invalid ROM directory");
            match rest {
                [d, file] => number(d) && file.strip_suffix(".dat").is_some_and(number),
                [file] => {
                    *file == "install.dat" || *file == format!("ftable{n}.dat") || *file == format!("vtable{n}.dat")
                }
                _ => false,
            }
        }
        ["mov", file] => file.ends_with(".pmv") || *file == "music999.bgw",
        [dir, .., file] if dir.strip_prefix("sound").is_some_and(|s| s.is_empty() || number(s)) => {
            file.rsplit_once('.').is_some_and(|(_, e)| matches!(e, "spw" | "bgw" | "rme" | "rmp" | "rmw"))
                || lower == "sound/win/se/_bitinfo.inf"
        }
        _ => false,
    };
    Ok(good.then(|| if lower.starts_with("rom") { lower.to_ascii_uppercase() } else { lower }))
}

fn add_manifest(map: &mut Assets, layer: &Layer, text: &str) -> Result<()> {
    let Layer { group, folder, prefix, updated } = *layer;
    let mut seen = HashSet::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let (raw, tag) = line.rsplit_once('=').context("Invalid server file list")?;
        let path = raw.replace('\\', "/");
        let Some(name) = path.strip_prefix(prefix) else { continue };
        // Other programs, docs, scripts and personal folders never enter the installation.
        if !name.to_ascii_lowercase().ends_with(".dat")
            && !name.eq_ignore_ascii_case("FFXiMain.dll")
            && !name.starts_with("mov/")
            && !name.starts_with("sound")
        {
            continue;
        }
        let Some(key) = asset_path(name)? else { continue };
        ensure!(tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_hexdigit()), "Unexpected server checksum");
        ensure!(seen.insert(key.clone()), "Duplicate file {key}");
        ensure!(group == "game" || key != "FFXiMain.dll", "Unexpected overlay DLL");
        map.insert(
            key,
            Asset {
                url: format!("{ORIGIN}/builds/main/{folder}/{}?v={updated}", path.replace(' ', "%20")),
                tag: tag.to_ascii_lowercase(),
                verified: false,
            },
        );
    }
    Ok(())
}
fn revisions(progress: &Progress) -> Result<Plan> {
    progress.check()?;
    let bytes = CLIENT.fetch(&format!("{ORIGIN}/launcher/launcher.json"), &progress.cancel, |mut body| {
        Ok(body.with_config().limit(2 << 20).read_to_vec()?)
    })?;
    Plan::parse(&bytes)
}

fn lists(plan: &Plan, progress: &Progress) -> Result<Assets> {
    let mut map = Assets::new();
    let checking = progress.checking_updates();
    for (index, layer) in plan.layers.iter().enumerate() {
        let group = layer.group;
        progress.check()?;
        if !checking {
            progress.report(
                Step::Manifest,
                index as u64,
                plan.layers.len() as u64,
                format!("Reading file list • {group}"),
            );
        }
        let text = CLIENT.fetch(&layer.manifest_url(), &progress.cancel, |mut response| {
            let mut text = String::new();
            let size = flate2::read::GzDecoder::new(response.as_reader().take(8 << 20))
                .take(16 << 20)
                .read_to_string(&mut text)?;
            ensure!(size < 16 << 20 && size > 0, "Invalid file list");
            Ok(text)
        })?;
        add_manifest(&mut map, layer, &text)?;
        if group == "game" {
            ensure!(map.len() > 45000 && map.len() < 100000, "Incomplete game file list");
        }
    }
    for key in ["FTABLE.DAT", "VTABLE.DAT", "FFXiMain.dll", "ROM10/VTABLE10.DAT", "ROM10/FTABLE10.DAT"] {
        ensure!(map.contains_key(key), "Missing {key} in the server list");
    }
    Ok(map)
}

fn stream(input: &mut dyn Read, mut out: impl Write, limit: u64, progress: &Progress) -> Result<(String, String)> {
    let mut sha = digest::Context::new(&SHA256);
    let mut tag = digest::Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    let mut buf = vec![0; 128 * 1024];
    let mut len = 0;
    loop {
        progress.check()?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        len += n as u64;
        ensure!(len <= limit, "File exceeds expected size");
        sha.update(&buf[..n]);
        tag.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    ensure!(len > 0, "Empty file");
    out.flush()?;
    let hex = |d: digest::Digest| d.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>();
    Ok((hex(tag.finish())[..6].to_owned(), hex(sha.finish())))
}

fn parallel<T: Sync>(
    items: &[T],
    workers: usize,
    progress: &Progress,
    task: impl Fn(usize, &T) -> Result<()> + Sync,
) -> Result<()> {
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for _ in 0..workers.min(items.len()) {
            handles.push(scope.spawn(|| {
                while !failed.load(Ordering::Relaxed) {
                    progress.check()?;
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    if let Err(e) = task(i, item) {
                        failed.store(true, Ordering::Relaxed);
                        return Err(e);
                    }
                }
                Ok(())
            }));
        }
        let mut result = Ok(());
        for h in handles {
            if let Err(e) = h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("Download thread stopped")))
                && result.is_ok()
            {
                result = Err(e)
            }
        }
        result
    })
}

/// Publish only complete streams. The Windows launcher's six-digit SHA-1 prefix is
/// an update hint, not a signature. HTTPS authenticates the source.
fn receive(
    root: &Path,
    rel: &str,
    input: &mut dyn Read,
    tag: &str,
    progress: &Progress,
    writer: &Mutex<Writer>,
) -> Result<()> {
    let path = horizon::checked(root, Path::new(rel))?;
    fs::create_dir_all(path.parent().unwrap())?;
    // CatsEye ships siblings such as se557.rme, .rmp and .rmw. Preserve
    // the extension so concurrent writers never publish each other's data.
    let part = path.with_added_extension("vana-part");
    ensure!(!part.is_symlink(), "Linked partial file");
    let (actual, hash) = stream(input, fs::File::create(&part)?, 1 << 30, progress)?;
    ensure!(actual == tag, "Incomplete or outdated file {rel}");
    if !writer.lock().unwrap().adopt(Path::new(rel), &part, &hash)? {
        fs::rename(part, path).with_context(|| format!("Installing {rel}"))?;
    }
    Ok(())
}

fn matching_hash(file: &Path, tag: &str, progress: &Progress) -> Result<Option<String>> {
    if !file.is_file() || file.metadata()?.len() == 0 {
        return Ok(None);
    }
    ensure!(!file.is_symlink(), "Linked game file");
    let (short, hash) = stream(&mut fs::File::open(file)?, io::sink(), 1 << 30, progress)?;
    Ok((short == tag).then_some(hash))
}

fn sync(
    root: &Path,
    sources: &[PathBuf],
    files: &Assets,
    workers: usize,
    progress: &Progress,
    fetch: impl Fn(&str, &Asset, &Mutex<Writer>) -> Result<()> + Sync,
) -> Result<()> {
    let profile = if root.ends_with(FFXI) { root.ancestors().nth(2).unwrap() } else { root };
    let writer = Mutex::new(Writer::open(profile)?);
    // Each optional source can disappear independently. Never let a stale profile
    // prevent a different server from fetching its own missing files.
    let sources: Vec<_> = sources
        .iter()
        .filter(|p| p.as_path() != root && !horizon::incomplete(p) && !p.is_symlink())
        .filter_map(|p| Index::open(p).ok().map(|index| (p.as_path(), index)))
        .collect();
    let result = sync_assets(root, &sources, files, workers, progress, &writer, fetch);
    // The pending marker blocks play until all files validate. Keep good downloads on retry.
    let mut completed = writer.into_inner().unwrap();
    if result.is_ok() {
        completed.retain(files.keys().map(Path::new));
        progress.report(Step::Verify, 0, 0, "Saving the shared file index".into());
        completed.finish()?;
    } else {
        completed.commit()?;
    }
    result
}

fn sync_assets(
    root: &Path,
    sources: &[(&Path, Index)],
    files: &Assets,
    workers: usize,
    progress: &Progress,
    writer: &Mutex<Writer>,
    fetch: impl Fn(&str, &Asset, &Mutex<Writer>) -> Result<()> + Sync,
) -> Result<()> {
    let tasks: Vec<_> = files.iter().filter(|(_, file)| !file.verified).collect();
    progress.report(Step::Compare, 0, tasks.len() as u64, format!("Checking {} files on this device", tasks.len()));
    let missing = std::sync::Mutex::new(Vec::new());
    let done = AtomicUsize::new(0);
    parallel(&tasks, PARALLEL, progress, |_, &(name, file)| {
        let rel = Path::new(name);
        let known = writer.lock().unwrap().lookup(rel);
        let path = match &known {
            Some(path) => path.clone(),
            None => horizon::checked(root, rel)?,
        };
        if let Some(hash) = matching_hash(&path, &file.tag, progress)? {
            if known.is_some() {
                ensure!(writer.lock().unwrap().reuse(rel, &path, hash)?, "Damaged shared DAT {name}");
            }
        } else {
            // The server owns the DLL, tables and install metadata. Match only
            // numbered DATs and media. Media is copied into the destination.
            let mut found = false;
            if crate::dat::library::numbered(rel) || name.starts_with("sound") || name.starts_with("mov/") {
                for (source, index) in sources {
                    let object = index.lookup(rel);
                    let local = match &object {
                        Some(p) => p.clone(),
                        None => match horizon::checked(source, rel) {
                            Ok(p) => p,
                            Err(_) => continue,
                        },
                    };
                    if local == path || local.parent().is_some_and(Path::is_symlink) {
                        continue;
                    }
                    progress.check()?;
                    let Ok(Some(hash)) = matching_hash(&local, &file.tag, progress) else { continue };
                    if object.is_some() && local.file_stem().and_then(|s| s.to_str()) != Some(hash.as_str()) {
                        continue;
                    }
                    if !writer.lock().unwrap().reuse(rel, &local, hash)? {
                        let Ok(mut input) = fs::File::open(&local) else { continue };
                        receive(root, name, &mut input, &file.tag, progress, writer)?;
                    }
                    found = true;
                    break;
                }
            }
            if !found {
                missing.lock().unwrap().push((name, file));
            }
        }
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        progress.report(Step::Compare, n as u64, tasks.len() as u64, format!("{n} / {} files checked", tasks.len()));
        Ok(())
    })?;
    let missing = missing.into_inner().unwrap();
    // A large difference justifies trying Square Enix once. Once a completed
    // base has participated in this comparison, fetch the entire remainder
    // through the same rate-limited client, regardless of how old the server is.
    if missing.len() > BASE_THRESHOLD
        && !sources.iter().any(|(game, _)| {
            (game.parent().is_some_and(crate::dat::library::is_base)
                || (!horizon::managed(game) && game.join(crate::patch::STAMP_FILE).is_file()))
                && super::firstrun::install_complete(game)
        })
    {
        return Err(NeedBase(missing.len()).into());
    }
    let downloaded = AtomicUsize::new(0);
    progress.report(Step::Changes, 0, missing.len() as u64, format!("0 / {} files downloaded", missing.len()));
    parallel(&missing, workers, progress, |_, &(name, file)| {
        fetch(name, file, writer)?;
        let n = downloaded.fetch_add(1, Ordering::Relaxed) + 1;
        progress.report(
            Step::Changes,
            n as u64,
            missing.len() as u64,
            format!("{n} / {} files downloaded", missing.len()),
        );
        Ok(())
    })
}

/// Only file-list providers can replace large numbers of individual requests
/// with a base install. An existing download must remain resumable in place.
fn prepare_sources(
    mut sources: Vec<PathBuf>,
    count: usize,
    base: Option<impl FnOnce() -> Result<PathBuf>>,
) -> Result<Vec<PathBuf>> {
    if sources.is_empty()
        && count > BASE_THRESHOLD
        && let Some(install) = base
    {
        sources.push(install()?);
    }
    Ok(sources)
}

#[derive(Debug)]
struct NeedBase(usize);

impl std::fmt::Display for NeedBase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} files missing. Finish or repair the Square Enix base to continue.", self.0)
    }
}
impl std::error::Error for NeedBase {}

fn with_base(
    mut sources: Vec<PathBuf>,
    base: Option<impl FnOnce() -> Result<PathBuf>>,
    mut apply: impl FnMut(&[PathBuf]) -> Result<()>,
) -> Result<()> {
    match apply(&sources) {
        Err(e) if e.is::<NeedBase>() && base.is_some() => {
            sources.push(base.unwrap()()?);
            apply(&sources)
        }
        result => result,
    }
}

#[derive(Debug)]
pub(super) struct VerificationRequired;

impl std::fmt::Display for VerificationRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Verify the installed files before updating CatsEyeXI.")
    }
}
impl std::error::Error for VerificationRequired {}

pub(super) fn catseye(
    root: &Path,
    sources: Vec<PathBuf>,
    progress: &Progress,
    incremental: bool,
    base: Option<impl FnOnce() -> Result<PathBuf>>,
    installed: bool,
) -> Result<(PathBuf, bool)> {
    let plan = revisions(progress)?;
    let revision = plan.layers.iter().map(|l| format!("{}-{}", l.group, l.updated)).collect::<Vec<_>>().join("/");
    // A normal Play needs only the provider's revision list. An explicit
    // repair still checks the content even if the revision hasn't changed.
    if incremental
        && installed
        && horizon::current_revision(root, CAT, "catseye:main", &revision)?
        && root.join(FILE_LIST).is_file()
    {
        return Ok((root.join("SquareEnix"), false));
    }
    let map = lists(&plan, progress)?;
    apply_catseye(root, sources, progress, incremental, base, installed, &revision, map, plan.workers)
}

/// Check an existing install without marking it pending or changing its files.
/// A missing baseline requires consent before checking the whole installation.
fn needs_changes(
    root: &Path,
    previous: &str,
    files: &mut Assets,
    incremental: bool,
    progress: &Progress,
) -> Result<bool> {
    progress.check()?;
    let game = root.join(FFXI);
    let mut removed = false;
    if let Some(saved) = InstalledFiles::load(root, previous) {
        removed = saved.tags.keys().any(|name| !files.contains_key(name));
        if incremental {
            for (name, asset) in files.iter_mut() {
                asset.verified = saved.tags.get(name) == Some(&asset.tag);
            }
        }
    } else if incremental {
        return Err(VerificationRequired.into());
    }
    let work: Vec<_> = files
        .iter_mut()
        .filter(|(_, file)| !file.verified)
        .map(|(name, file)| (name, file, AtomicBool::new(false)))
        .collect();
    if work.is_empty() {
        return Ok(removed);
    }
    let index = Index::open(&game)?;
    let done = AtomicUsize::new(0);
    let total = work.len() as u64;
    let checking = progress.checking_updates();
    if !checking {
        progress.report(Step::Compare, 0, total, "Checking installed files".into());
    }
    parallel(&work, PARALLEL, progress, |_, (name, asset, checked)| {
        let rel = Path::new(name);
        let known = index.lookup(rel);
        let path = match &known {
            Some(path) => path.clone(),
            None => horizon::checked(&game, rel)?,
        };
        if let Some(hash) = matching_hash(&path, &asset.tag, progress)? {
            ensure!(
                known.is_none() || path.file_stem().and_then(|s| s.to_str()) == Some(&hash),
                "Damaged shared DAT {name}"
            );
            checked.store(true, Ordering::Relaxed);
        }
        if !checking {
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            progress.report(Step::Compare, n as u64, total, format!("{n} / {total} files checked"));
        }
        Ok(())
    })?;
    progress.check()?;
    for (_, file, checked) in work {
        file.verified = checked.into_inner();
    }
    Ok(removed || files.values().any(|file| !file.verified))
}

fn apply_catseye(
    root: &Path,
    sources: Vec<PathBuf>,
    progress: &Progress,
    incremental: bool,
    base: Option<impl FnOnce() -> Result<PathBuf>>,
    installed: bool,
    revision: &str,
    mut map: Assets,
    workers: usize,
) -> Result<(PathBuf, bool)> {
    progress.check()?;
    let dest = root.join(FFXI);
    let previous = horizon::installed_revision(root, CAT, "catseye:main")?;
    if incremental && (horizon::pending(&root.join("SquareEnix")) || installed && previous.is_none()) {
        return Err(VerificationRequired.into());
    }
    if let Some(previous) = previous {
        // Only the same published revision can seed an older install without a scan.
        if incremental && !horizon::current_revision(root, CAT, "catseye:main", &previous)? {
            return Err(VerificationRequired.into());
        }
        if incremental && previous == revision
            || (incremental || !horizon::missing_resources(root)?)
                && !needs_changes(root, &previous, &mut map, incremental, progress)?
        {
            progress.check()?;
            horizon::acknowledge_revision(root, CAT, "catseye:main", &previous, revision)?;
            InstalledFiles::save(root, revision, map);
            return Ok((root.join("SquareEnix"), false));
        }
    }
    // Try all local sources first. A large remaining difference can still
    // need a base after a previous installation has been removed.
    let mut base = base;
    let initial = if !installed && sources.is_empty() { base.take() } else { None };
    let sources = prepare_sources(sources, map.len(), initial)?;
    progress.check()?;
    let result = horizon::managed_install(root, CAT, "catseye:main", revision, || {
        horizon::checked(root, Path::new(FFXI))?;
        fs::create_dir_all(&dest)?;
        with_base(sources, base, |local| {
            sync(&dest, local, &map, workers, progress, |name, asset, writer| {
                CLIENT.fetch(&asset.url, &progress.cancel, |mut body| {
                    receive(&dest, name, &mut body.as_reader(), &asset.tag, progress, writer)
                })
            })
        })?;
        progress.report(Step::Verify, 0, 0, "Checking the game files and command table".into());
        Ok(())
    })?;
    InstalledFiles::save(root, revision, map);
    Ok((result, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"{"r2_concurrency":2,"builds":[
            {"tag":"test","name":"game","updated":1},
            {"tag":"main","name":"cexi-ui","folder":"builds\\main\\cexi-ui","updated":300},
            {"tag":"main","name":"game","folder":"builds\\main\\Game","updated":100.0},
            {"tag":"main","name":"ashita","folder":"builds\\main\\Ashita","updated":200}
        ]}"#;
    #[test]
    fn plan_obeys_lower_limits_and_rejects_ambiguous_builds() -> Result<()> {
        let parse = |config: String| Plan::parse(config.as_bytes());
        assert_eq!(parse(CONFIG.replace(":2,", ":30,"))?.workers, 4);
        for malformed in [
            CONFIG.replace(":2,", ":0,"),
            CONFIG.replace("100.0", "100.5"),
            CONFIG.replace("100.0", "-1"),
            CONFIG.replace("test", "main"),
            CONFIG.replace("ashita", "missing"),
            CONFIG.replace("Game", "../elsewhere"),
        ] {
            assert!(parse(malformed).is_err());
        }
        Ok(())
    }

    #[test]
    fn revision_stays_with_the_winning_manifest() -> Result<()> {
        let plan = Plan::parse(CONFIG.as_bytes())?;
        assert_eq!(plan.workers, 2);
        let mut files = Assets::new();
        for (layer, text) in plan.layers.iter().zip([
            "FINAL FANTASY XI/ROM/0/1.DAT=aaaaaa\nFINAL FANTASY XI/ROM/0/2.DAT=bbbbbb",
            "polplugins/DATs/catseyexi/ROM/0/2.DAT=cccccc",
            "ROM/0/2.DAT=dddddd",
        ]) {
            add_manifest(&mut files, layer, text)?;
        }
        assert!(plan.layers[1].manifest_url().ends_with("/launcher/build_main_ashita.gz?v=200"));
        assert!(files["ROM/0/1.DAT"].url.ends_with("/Game/FINAL%20FANTASY%20XI/ROM/0/1.DAT?v=100"));
        assert!(files["ROM/0/2.DAT"].url.ends_with("/cexi-ui/ROM/0/2.DAT?v=300"));
        assert_eq!(files["ROM/0/2.DAT"].tag, "dddddd");
        Ok(())
    }
    #[test]
    fn missing_baseline_never_starts_an_automatic_full_comparison() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vana-verify-request-{}", std::process::id()));
        let game = root.join(FFXI);
        fs::create_dir_all(&game)?;
        for name in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            fs::write(game.join(name), b"abc")?;
        }
        let apply = |revision: &str, incremental: bool, p: &Progress| {
            let mut files = Assets::new();
            add_manifest(&mut files, &Layer::new("game", 200)?, "FINAL FANTASY XI/FFXiMain.dll=a9993e")?;
            apply_catseye(&root, vec![], p, incremental, None::<fn() -> Result<PathBuf>>, true, revision, files, 1)
        };
        fs::write(
            root.join(".vana-install.json"),
            br#"{"format":"vana-zip-1","source":"catseye:main","version":"old","build":1}"#,
        )?;
        let p = Progress::default();
        assert!(apply("new", true, &p).is_err());
        assert_ne!(p.transfer.lock().unwrap().step, Step::Compare);
        assert!(horizon::current_revision(&root, CAT, "catseye:main", "old")?);
        // Fetching the matching manifest can establish a baseline without reading game data.
        apply("old", true, &p)?;
        assert_ne!(p.transfer.lock().unwrap().step, Step::Compare);
        assert!(InstalledFiles::load(&root, "old").is_some());
        apply("new", true, &p)?;
        assert_ne!(p.transfer.lock().unwrap().step, Step::Compare);
        let explicit = Progress::default();
        apply("new", false, &explicit)?;
        assert_eq!(explicit.transfer.lock().unwrap().step, Step::Compare);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn timestamp_change_with_same_files_leaves_install_playable() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vana-stamp-{}", std::process::id()));
        let game = root.join(FFXI);
        fs::create_dir_all(&game)?;
        for name in ["FFXiMain.dll", "FTABLE.DAT", "VTABLE.DAT"] {
            fs::write(game.join(name), b"abc")?;
        }
        fs::write(
            root.join(".vana-install.json"),
            br#"{"format":"vana-zip-1","source":"catseye:main","version":"old","build":1}"#,
        )?;
        let mut files = Assets::new();
        add_manifest(&mut files, &Layer::new("game", 200)?, "FINAL FANTASY XI/FFXiMain.dll=a9993e")?;
        InstalledFiles::save(&root, "old", files);
        let mut files = Assets::new();
        add_manifest(&mut files, &Layer::new("game", 200)?, "FINAL FANTASY XI/FFXiMain.dll=a9993e")?;
        let result = apply_catseye(
            &root,
            vec![],
            &Progress::default(),
            true,
            None::<fn() -> Result<PathBuf>>,
            true,
            "new",
            files,
            1,
        );
        assert!(!horizon::pending(&root.join("SquareEnix")));
        assert_eq!(result?, (root.join("SquareEnix"), false));
        assert!(horizon::current_revision(&root, CAT, "catseye:main", "new")?);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn timestamp_only_republish_after_restart_skips_local_comparison() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vana-republish-{}", std::process::id()));
        let game = root.join(FFXI);
        fs::create_dir_all(&game)?;
        for name in ["FFXiMain.dll", "FTABLE.DAT", "VTABLE.DAT"] {
            fs::write(game.join(name), b"abc")?;
        }
        fs::write(
            root.join(".vana-install.json"),
            br#"{"format":"vana-zip-1","source":"catseye:main","version":"old","build":1}"#,
        )?;
        for updated in [200, 300] {
            let mut files = Assets::new();
            add_manifest(&mut files, &Layer::new("game", updated)?, "FINAL FANTASY XI/FFXiMain.dll=a9993e")?;
            let p = Progress::default();
            let revision = format!("v{updated}");
            // Start with a manual check and then reopen for an incremental update.
            apply_catseye(
                &root,
                vec![],
                &p,
                updated != 200,
                None::<fn() -> Result<PathBuf>>,
                true,
                &revision,
                files,
                1,
            )?;
            assert!(horizon::current_revision(&root, CAT, "catseye:main", &revision)?);
            if updated == 300 {
                assert_ne!(p.transfer.lock().unwrap().step, Step::Compare);
            }
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn republished_files_update_one_override_and_keep_the_unchanged_mapping() -> Result<()> {
        let scratch = std::env::temp_dir().join(format!("vana-tag-changes-{}", std::process::id()));
        let root = scratch.join("Library/profiles/cat");
        let game = root.join(FFXI);
        fs::create_dir_all(&game)?;
        let p = Progress::default();
        let list = "FINAL FANTASY XI/ROM/0/1.DAT=a9993e\nFINAL FANTASY XI/ROM/0/2.DAT=a9993e";
        let mut files = Assets::new();
        add_manifest(&mut files, &Layer::new("game", 100)?, list)?;
        let mut writer = Writer::open(&root)?;
        for name in files.keys() {
            writer.put(Path::new(name), &mut &b"abc"[..])?;
        }
        writer.commit()?;
        InstalledFiles::save(&root, "old", files);
        let mut next = Assets::new();
        add_manifest(&mut next, &Layer::new("game", 200)?, list)?;
        add_manifest(&mut next, &Layer::new("cexi-ui", 200)?, "ROM/0/2.DAT=86f7e4")?;
        assert!(needs_changes(&root, "old", &mut next, true, &p)?);
        assert_eq!(p.transfer.lock().unwrap().total, 1);
        sync(&game, &[], &next, 1, &p, |path, asset, writer| {
            assert_eq!(path, "ROM/0/2.DAT");
            receive(&game, path, &mut &b"a"[..], &asset.tag, &p, writer)
        })?;
        let index = Index::open(&game)?;
        assert_eq!(fs::read(index.lookup(Path::new("ROM/0/1.DAT")).unwrap())?, b"abc");
        assert_eq!(fs::read(index.lookup(Path::new("ROM/0/2.DAT")).unwrap())?, b"a");
        fs::remove_dir_all(scratch)?;
        Ok(())
    }

    #[test]
    fn cancelled_or_unreadable_check_keeps_the_last_verified_revision() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vana-check-cancel-{}", std::process::id()));
        let game = root.join(FFXI);
        fs::create_dir_all(&game)?;
        for name in ["FFXiMain.dll", "FTABLE.DAT", "VTABLE.DAT"] {
            fs::write(game.join(name), b"abc")?;
        }
        fs::write(
            root.join(".vana-install.json"),
            br#"{"format":"vana-zip-1","source":"catseye:main","version":"old","build":1}"#,
        )?;
        let p = Progress::default();
        for cancel in [false, true] {
            p.cancel.store(cancel, Ordering::Relaxed);
            let mut files = Assets::new();
            files.insert("../invalid.DAT".into(), Asset { tag: "a9993e".into(), url: String::new(), verified: false });
            assert!(
                apply_catseye(&root, vec![], &p, true, None::<fn() -> Result<PathBuf>>, true, "new", files, 1).is_err()
            );
            assert!(horizon::current_revision(&root, CAT, "catseye:main", "old")?);
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn stale_or_invalid_file_lists_require_explicit_verification() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vana-list-fallback-{}", std::process::id()));
        let game = root.join(FFXI);
        fs::create_dir_all(&game)?;
        let list = "FINAL FANTASY XI/ROM/0/1.DAT=a9993e";
        for cache in [r#"{"revision":"wrong","tags":{"ROM/0/1.DAT":"a9993e"}}"#, "{"] {
            fs::write(root.join(FILE_LIST), cache)?;
            let mut files = Assets::new();
            add_manifest(&mut files, &Layer::new("game", 200)?, list)?;
            let p = Progress::default();
            assert!(needs_changes(&root, "old", &mut files, true, &p).unwrap_err().is::<VerificationRequired>());
            assert_ne!(p.transfer.lock().unwrap().step, Step::Compare);
            assert!(needs_changes(&root, "old", &mut files, false, &p)?);
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn large_difference_continues_after_one_base_and_reuses_it_next_time() -> Result<()> {
        use crate::dat::library;
        let temp = std::env::temp_dir().join(format!("vana-large-diff-{}", std::process::id()));
        let home = temp.join("Game/Vana");
        let base = home.join("Bases").join(CAT);
        let game = library::game_path(&base);
        let dest = home.join("Library/profiles").join(CAT).join(FFXI);
        let other = temp.join("other/FINAL FANTASY XI");
        fs::create_dir_all(&dest)?;
        fs::create_dir_all(&other)?;
        let mut files = Assets::new();
        for i in 0..4098 {
            files.insert(
                format!("ROM/{}/{}.DAT", i / 128, i % 128),
                Asset { url: String::new(), tag: "a9993e".into(), verified: false },
            );
        }
        let downloaded = AtomicUsize::new(0);
        let compare = |local: &[PathBuf]| {
            sync(&dest, local, &files, PARALLEL, &Progress::default(), |name, _, _| {
                assert_ne!(name, "ROM/0/0.DAT");
                downloaded.fetch_add(1, Ordering::Relaxed);
                Ok(())
            })
        };
        let mut bases = 0;
        with_base(
            vec![other],
            Some(|| {
                assert_eq!(downloaded.load(Ordering::Relaxed), 0);
                bases += 1;
                fs::create_dir_all(game.join("ROM/0"))?;
                for file in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll", crate::patch::STAMP_FILE, "ROM/0/0.DAT"] {
                    fs::write(game.join(file), b"abc")?;
                }
                library::pool_base(&base, |_, _| Ok(()))?;
                Ok(game.clone())
            }),
            compare,
        )?;
        assert_eq!(bases, 1);
        assert_eq!(downloaded.swap(0, Ordering::Relaxed), 4097);
        with_base(vec![game.clone()], Some(|| panic!("base already installed")), compare)?;
        assert_eq!(downloaded.load(Ordering::Relaxed), 4097);
        // An interrupted base must not authorise bulk downloads. A smaller
        // remainder can still proceed directly, including exactly 4,096 files.
        fs::write(base.join(".vana-installing"), b"unfinished")?;
        assert!(compare(std::slice::from_ref(&game)).unwrap_err().is::<NeedBase>());
        assert_eq!(downloaded.load(Ordering::Relaxed), 4097);
        files.pop_last();
        let direct = AtomicUsize::new(0);
        sync(&dest, &[], &files, PARALLEL, &Progress::default(), |_, _, _| {
            direct.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })?;
        assert_eq!(direct.load(Ordering::Relaxed), 4096);
        fs::remove_dir_all(temp)?;
        Ok(())
    }

    #[test]
    fn too_many_missing_files_trigger_one_base_then_retry() -> Result<()> {
        let mut attempts = 0;
        let other = PathBuf::from("other");
        let base = PathBuf::from("base");
        with_base(vec![other.clone()], Some(|| Ok(base.clone())), |sources| {
            attempts += 1;
            if sources.len() == 1 {
                return Err(NeedBase(5000).into());
            }
            assert_eq!(sources, &[other.clone(), base.clone()]);
            Ok(())
        })?;
        assert_eq!(attempts, 2);
        let fail = with_base(vec![], Some(|| panic!("no base on network errors")), |_| anyhow::bail!("offline"));
        assert_eq!(fail.unwrap_err().to_string(), "offline");
        Ok(())
    }

    #[test]
    fn large_per_file_installs_bootstrap_only_without_usable_files() -> Result<()> {
        let base = PathBuf::from("SquareEnix/FINAL FANTASY XI");
        let unused = || -> Result<PathBuf> { panic!("unnecessary base download") };
        assert_eq!(prepare_sources(vec![], 66_109, Some(|| Ok(base.clone())))?, vec![base.clone()]);
        assert_eq!(prepare_sources(vec![base.clone()], 66_109, Some(unused))?, vec![base]);
        assert!(prepare_sources(vec![], BASE_THRESHOLD, Some(unused))?.is_empty());
        // A partial or complete target is resumable in place.
        assert!(prepare_sources(vec![], 66_109, None::<fn() -> Result<PathBuf>>)?.is_empty());
        Ok(())
    }

    #[test]
    fn base_first_downloads_only_catseye_changes_and_keeps_the_base_version() -> Result<()> {
        use crate::dat::library;
        let temp = std::env::temp_dir().join(format!("vana-base-sync-{}", std::process::id()));
        let home = temp.join("Game/Vana");
        let base = home.join("Bases").join(CAT);
        let src = library::game_path(&base);
        let dest = home.join("Library/profiles").join(CAT).join(FFXI);
        let same = Path::new("ROM/0/1.DAT");
        let changed = Path::new("ROM/0/2.DAT");
        fs::create_dir_all(src.join("ROM/0"))?;
        fs::create_dir_all(&dest)?;
        fs::write(src.join(same), b"abc")?;
        fs::write(src.join(changed), b"se")?;
        library::pool_base(&base, |_, _| Ok(()))?;
        let mut files = Assets::new();
        add_manifest(
            &mut files,
            &Layer::new("game", 100).unwrap(),
            "FINAL FANTASY XI/ROM/0/1.DAT=a9993e\nFINAL FANTASY XI/ROM/0/2.DAT=589c22",
        )?;
        let p = Progress::default();
        sync(&dest, std::slice::from_ref(&src), &files, PARALLEL, &p, |file, asset, writer| {
            assert_eq!(file, "ROM/0/2.DAT");
            receive(&dest, file, &mut &b"def"[..], &asset.tag, &p, writer)
        })?;
        let server = Index::open(&dest)?;
        let se = Index::open(&src)?;
        assert_eq!(se.lookup(same), server.lookup(same));
        assert_eq!(fs::read(server.lookup(changed).unwrap())?, b"def");
        assert_eq!(fs::read(se.lookup(changed).unwrap())?, b"se");
        assert!(!dest.join(same).exists() && !src.join(same).exists());
        fs::remove_dir_all(temp)?;
        Ok(())
    }

    #[test]
    fn server_sync_reuses_shared_dats_but_fetches_the_target_dll() -> Result<()> {
        let scratch = std::env::temp_dir().join(format!("vana-shared-sync-{}", std::process::id()));
        fs::create_dir(&scratch)?;
        let profiles = scratch.join("Library/profiles");
        let one = profiles.join("one");
        let two = profiles.join("two");
        fs::create_dir_all(one.join(FFXI))?;
        fs::create_dir_all(two.join(FFXI))?;
        let name = Path::new("ROM/0/1.DAT");
        let mut writer = Writer::open(&one)?;
        assert!(writer.put(name, &mut &b"abc"[..])?);
        writer.commit()?;
        fs::write(one.join(".vana-install.json"), br#"{"source":"local","build":1}"#)?;
        fs::write(one.join(FFXI).join("FFXiMain.dll"), b"abc")?;
        let src = one.join(FFXI);
        let dest = two.join(FFXI);
        let mut files = Assets::new();
        add_manifest(
            &mut files,
            &Layer::new("game", 100).unwrap(),
            "FINAL FANTASY XI/ROM/0/1.DAT=a9993e\nFINAL FANTASY XI/FFXiMain.dll=a9993e",
        )?;
        let p = Progress::default();
        sync(&dest, std::slice::from_ref(&src), &files, PARALLEL, &p, |file, asset, w| {
            assert_eq!(file, "FFXiMain.dll");
            receive(&dest, file, &mut &b"abc"[..], &asset.tag, &p, w)
        })?;
        assert!(dest.join("FFXiMain.dll").is_file());
        assert!(!dest.join(name).exists());
        assert_eq!(Index::open(&dest)?.lookup(name), writer.lookup(name));
        sync(&dest, &[], &files, PARALLEL, &p, |_, _, _| panic!("install changed"))?;
        files.remove("ROM/0/1.DAT");
        sync(&dest, &[], &files, PARALLEL, &p, |_, _, _| panic!("unexpected download"))?;
        assert!(Index::open(&dest)?.lookup(name).is_none());
        assert_eq!(fs::read(writer.lookup(name).unwrap())?, b"abc");
        fs::remove_dir_all(scratch)?;
        Ok(())
    }

    #[test]
    fn a_legacy_install_can_supply_a_missing_dat_but_never_another_servers_dll() -> Result<()> {
        let scratch = std::env::temp_dir().join(format!("vana-reuse-old-{}", std::process::id()));
        let src = scratch.join("Horizon").join(FFXI);
        let profile = scratch.join("Library/profiles/cats");
        let dest = profile.join(FFXI);
        let name = Path::new("ROM/0/1.DAT");
        fs::create_dir_all(src.join("ROM/0"))?;
        fs::create_dir_all(&dest)?;
        fs::write(scratch.join("Horizon/.horizon-vana.json"), br#"{"build":21,"source":""}"#)?;
        fs::write(src.join(name), b"abc")?;
        fs::write(src.join("FFXiMain.dll"), b"abc")?;
        let mut files = Assets::new();
        add_manifest(
            &mut files,
            &Layer::new("game", 100)?,
            "FINAL FANTASY XI/ROM/0/1.DAT=a9993e\nFINAL FANTASY XI/FFXiMain.dll=a9993e",
        )?;
        let progress = Progress::default();
        let stale = scratch.join("stale");
        fs::create_dir_all(stale.join("ROM/0"))?;
        fs::write(stale.join(name), b"old")?;
        let result = sync(&dest, &[stale, src.clone()], &files, PARALLEL, &progress, |file, a, w| {
            ensure!(file == "FFXiMain.dll", "Unexpected download of {file}");
            receive(&dest, file, &mut &b"abc"[..], &a.tag, &progress, w)
        });
        let source_unchanged = fs::read(src.join(name))?;
        let stored = Index::open(&dest)?.lookup(name);
        let shared = stored.as_ref().is_some_and(|p| p.is_file());
        fs::remove_dir_all(scratch)?;
        result?;
        assert!(shared);
        assert_eq!(source_unchanged, b"abc");
        Ok(())
    }

    #[test]
    fn overlapping_catseye_sound_files_keep_their_own_bytes() -> Result<()> {
        // Start the second stream after the first has opened its staging file.
        struct Interleave<F>(Option<F>);
        impl<F: FnOnce()> Read for Interleave<F> {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                self.0.take().unwrap()();
                Ok(0)
            }
        }
        let root = std::env::temp_dir().join(format!("vana-sounds-{}", std::process::id()));
        fs::create_dir(&root)?;
        let writer = Mutex::new(Writer::open(&root)?);
        let p = Progress::default();
        let rmp = "sound/win/se/se557/se557.rmp";
        let rmw = "sound/win/se/se557/se557.rmw";
        let nested = Interleave(Some(|| {
            receive(&root, rmw, &mut &b"def"[..], "589c22", &p, &writer).unwrap();
        }));
        let result = receive(&root, rmp, &mut nested.chain(&b"abc"[..]), "a9993e", &p, &writer);
        let first = fs::read(root.join(rmp));
        let second = fs::read(root.join(rmw));
        fs::remove_dir_all(root)?;
        result?;
        assert_eq!(first?, b"abc");
        assert_eq!(second?, b"def");
        Ok(())
    }

    #[test]
    fn sync_reuses_matches_and_retries_only_bad_assets() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vana-sync-{}", std::process::id()));
        fs::create_dir(&root)?;
        let src = root.join("base");
        let dest = root.join("game");
        fs::create_dir_all(src.join("ROM/0"))?;
        fs::write(src.join("ROM/0/1.DAT"), b"abc")?;
        let mut files = Assets::new();
        add_manifest(
            &mut files,
            &Layer::new("game", 100).unwrap(),
            "FINAL FANTASY XI/ROM/0/1.DAT=a9993e\nFINAL FANTASY XI/ROM/0/2.DAT=a9993e",
        )?;
        let p = Progress::default();
        let fetch = |name: &str, a: &Asset, writer: &Mutex<Writer>| {
            assert_eq!(name, "ROM/0/2.DAT");
            receive(&dest, name, &mut &b"abc"[..], &a.tag, &p, writer)
        };
        sync(&dest, std::slice::from_ref(&src), &files, PARALLEL, &p, fetch)?;
        assert!(
            receive(&dest, "ROM/0/2.DAT", &mut &b"bad"[..], "a9993e", &p, &Mutex::new(Writer::open(&dest)?)).is_err()
        );
        sync(&dest, std::slice::from_ref(&src), &files, PARALLEL, &p, |_, _, _| {
            panic!("matching files should be reused")
        })?;
        assert_eq!(fs::read(src.join("ROM/0/1.DAT"))?, b"abc");
        assert!(!src.join("ROM/0/2.DAT").exists());
        p.cancel.store(true, Ordering::Relaxed);
        assert!(sync(&dest, std::slice::from_ref(&src), &files, PARALLEL, &p, fetch).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires locally downloaded CatsEyeXI manifests"]
    fn official_catseye_manifests() -> Result<()> {
        let dir = PathBuf::from(std::env::var("VANA_CX_MANIFESTS")?);
        let mut files = Assets::new();
        for group in ["game", "ashita", "cexi-ui"] {
            let mut data = String::new();
            flate2::read::GzDecoder::new(fs::File::open(dir.join(format!("build_main_{group}.gz")))?)
                .read_to_string(&mut data)?;
            add_manifest(&mut files, &Layer::new(group, 100)?, &data)?;
        }
        eprintln!("{} assets", files.len());
        for key in ["FTABLE.DAT", "VTABLE.DAT", "FFXiMain.dll", "ROM10/VTABLE10.DAT", "ROM10/FTABLE10.DAT"] {
            ensure!(files.contains_key(key), "Missing {key}");
        }
        ensure!(files.len() > 60000, "Unexpected number of files");
        Ok(())
    }

    #[test]
    fn server_assets_use_the_game_path_and_isolate_the_pack() {
        assert_eq!(asset_path("mov/music999.bgw").unwrap().as_deref(), Some("mov/music999.bgw"));
        assert_eq!(asset_path("mov/helper.exe").unwrap(), None);
        let mut files = std::collections::BTreeMap::new();
        let list = "FINAL FANTASY XI\\ROM\\0\\4.DAT=111111\nFINAL FANTASY XI\\USER\\1\\data.dat=222222\nPlayOnlineViewer\\viewer.exe=333333";
        add_manifest(&mut files, &Layer::new("game", 100).unwrap(), list).unwrap();
        assert_eq!(files.len(), 1);
        assert!(files["ROM/0/4.DAT"].url.contains("/Game/FINAL%20FANTASY%20XI/ROM/0/4.DAT"));
        add_manifest(
            &mut files,
            &Layer::new("ashita", 200).unwrap(),
            "polplugins\\DATs\\catseyexi\\ROM\\0\\4.DAT=444444",
        )
        .unwrap();
        assert_eq!(files["ROM/0/4.DAT"].tag, "444444");
        assert!(
            add_manifest(&mut files, &Layer::new("game", 100).unwrap(), "FINAL FANTASY XI/../USER/1.DAT=000000")
                .is_err()
        );
    }
}
