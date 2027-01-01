//! Opt-in server installations. Only the player chooses a local folder.
//! The server catalogue and the client and retail updaters stay independent.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]
use crate::dat::library::{self, Writer};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

mod vanadreams;
pub(super) const DREAMS: &str = "vanadreams.online";
pub(super) const DREAMS_SOURCE: &str = "vanadreams:client";

const API: &str = "https://api.horizonxi.com/api/v1/launcher";
const GAME: &str = "SquareEnix/FINAL FANTASY XI";
const MARK: &str = ".horizon-vana.json";
const OTHER: &str = ".vana-install.json";

#[derive(Clone, Default, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
struct State {
    format: String,
    build: u32,
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending: Option<u32>,
    source: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    server: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    chunks: Vec<String>,
}

pub fn managed(game: &Path) -> bool {
    game.parent()
        .and_then(Path::parent)
        .is_some_and(|r| library::is_profile(r) || r.join(MARK).is_file() || r.join(OTHER).is_file())
}

pub fn incomplete(game: &Path) -> bool {
    let Some(root) = game.parent().and_then(Path::parent) else { return false };
    if library::is_profile(root)
        && (!library::has_index(root)
            || (!root.join(MARK).is_file() && !root.join(OTHER).is_file())
            || library::media_base(game).is_err())
    {
        return true;
    }
    [MARK, OTHER].iter().any(|m| {
        let path = root.join(m);
        path.exists() && read_state(&path).is_none_or(|s| s.pending.is_some() || s.build == 0)
    })
}

fn read_state(file: &Path) -> Option<State> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

fn state(root: &Path, source: &str) -> Result<State> {
    ensure!(root.is_absolute() && !root.is_symlink(), "Choose a separate folder");
    let (name, format) = if source.is_empty() { (MARK, "horizon-vana-1") } else { (OTHER, "vana-zip-1") };
    let file = root.join(name);
    if let Some(s) = read_state(&file) {
        ensure!(s.format == format && s.source == source && !file.is_symlink(), "Different installation source");
        return Ok(s);
    }
    ensure!(
        !root.exists() || fs::read_dir(root)?.next().is_none(),
        "That folder is occupied. Choose a new folder or select Existing install."
    );
    Ok(State { format: format.into(), source: source.into(), ..Default::default() })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Base {
    base_game_version: u32,
    base_game_marketing_version: String,
    base_game_magnet_link: String,
    base_zip_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Feed {
    latest_version: u32,
    install_data: Base,
    update_data: Vec<Update>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Update {
    version: u32,
    marketing_version: String,
    update_zip_name: String,
    update_magnet_link: String,
    #[serde(default)]
    delete_files: Vec<String>,
}

/// A server may publish an ordered list of HTTPS ZIPs, starting with its full install.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    build: u32,
    version: String,
    url: String,
    size: u64,
    sha256: String,
    #[serde(default)]
    delete: Vec<String>,
    // Only built-in adapters can change the root of a package.
    #[serde(skip)]
    prefix: Option<&'static str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    format: u32,
    name: String,
    server: String,
    #[serde(default)]
    catalogue: String,
    archives: Vec<Archive>,
}

pub(super) struct Plan {
    root: PathBuf,
    current: State,
    name: String,
    server: String,
    catalogue: String,
    items: Vec<Archive>,
}

fn fetch<T: serde::de::DeserializeOwned>(url: &str) -> Result<T> {
    ensure!(url.starts_with("https://"), "Use HTTPS");
    let mut r = agent().get(url).call()?;
    Ok(serde_json::from_slice(&r.body_mut().with_config().limit(4 * 1024 * 1024).read_to_vec()?)?)
}

fn horizon_chain(doc: Feed, updates: Vec<Update>, have: u32) -> Result<Vec<Archive>> {
    let b = doc.install_data;
    let after = if have == 0 { b.base_game_version } else { have };
    ensure!(after >= b.base_game_version && after <= doc.latest_version, "Build outside the current install chain");
    let newer = |v: Vec<Update>| -> Result<BTreeMap<u32, Update>> {
        let mut sorted = BTreeMap::new();
        for row in v.into_iter().filter(|u| u.version > after) {
            ensure!(sorted.entry(row.version).or_insert_with(|| row.clone()) == &row, "Conflicting updates");
        }
        Ok(sorted)
    };
    let rows = newer(updates)?;
    ensure!(
        rows == newer(doc.update_data)? && rows.keys().copied().eq((after..doc.latest_version).map(|i| i + 1)),
        "Horizon feeds disagree or have missing builds"
    );
    let base = Update {
        version: b.base_game_version,
        marketing_version: b.base_game_marketing_version,
        update_zip_name: b.base_zip_name,
        update_magnet_link: b.base_game_magnet_link,
        delete_files: vec![],
    };
    let mut items = Vec::new();
    for u in (have == 0).then_some(base).into_iter().chain(rows.into_values()) {
        let url = u.update_magnet_link;
        let name = u.update_zip_name;
        ensure!(name.starts_with("HorizonXI") && name.ends_with(".zip") && safe_name(&name), "Unexpected ZIP name");
        let query = url.strip_prefix("magnet:?").context("Missing magnet")?;
        ensure!(query.split('&').filter_map(|x| x.strip_prefix("dn=")).eq([name.as_str()]), "Archive name mismatch");
        ensure!(
            query
                .split('&')
                .filter_map(|v| v.strip_prefix("xt=urn:btih:"))
                .any(|v| v.len() == 40 && v.bytes().all(|c| c.is_ascii_hexdigit())),
            "Missing torrent hash"
        );
        let size = query.split('&').find_map(|x| x.strip_prefix("xl=")).context("Missing size")?.parse()?;
        ensure!(size > 0 && size < 64_000_000_000, "Invalid update size");
        items.push(Archive {
            build: u.version,
            version: u.marketing_version,
            url,
            size,
            sha256: String::new(),
            prefix: None,
            delete: u.delete_files,
        });
    }
    Ok(items)
}

/// Version markers alone cannot prove that the installed payload still exists.
/// Only indexed resources and required files count. Unused table entries are
/// common in older clients and must not trigger a new download.
pub(super) fn missing_resources(root: &Path) -> Result<bool> {
    if missing_startup_files(root)? {
        return Ok(true);
    }
    if !library::is_profile(root) {
        return Ok(false);
    }
    Ok(!library::Index::open(&root.join(GAME))?.missing_hashes()?.is_empty())
}

// Routine checks never enumerate the shared pool. These are the fixed
// prerequisites for opening the game, independent of the number of DATs.
fn missing_startup_files(root: &Path) -> Result<bool> {
    let game = root.join(GAME);
    for file in [game.join("VTABLE.DAT"), game.join("FTABLE.DAT"), crate::dat::ffximain(&game)] {
        if !file.try_exists()? || file.metadata()?.len() == 0 {
            return Ok(true);
        }
    }
    Ok(library::is_profile(root) && (!library::has_index(root) || library::media_base(&game).is_err()))
}

/// Recover an indexed DAT from a flat installation or a different library
/// before proposing a full package download. Never edit the source or tables.
fn restore_local(root: &Path, sources: &[PathBuf], progress: &Progress) -> Result<bool> {
    if sources.is_empty() || !library::has_index(root) || !library::is_profile(root) {
        return Ok(false);
    }
    let mut writer = Writer::open(root)?;
    let missing = writer.missing_paths()?;
    if missing.is_empty() {
        return Ok(false);
    }
    #[cfg(target_os = "android")]
    let _storage = super::server_picker::changing_files(root);
    progress.note("Checking for matching files on this device…".into());
    let candidates: Vec<_> = sources
        .iter()
        .filter(|game| !game.is_symlink() && !incomplete(game))
        .filter_map(|game| library::Index::open(game).ok().map(|index| (game, index)))
        .collect();
    for rel in missing {
        progress.check()?;
        if writer.lookup(&rel).is_some_and(|p| p.is_file()) {
            continue;
        }
        for (game, index) in &candidates {
            let Some(path) = index.lookup(&rel).or_else(|| checked(game, &rel).ok()) else { continue };
            if path.is_symlink() || path.parent().is_some_and(Path::is_symlink) || !path.is_file() {
                continue;
            }
            if let Ok(mut input) = fs::File::open(path)
                && writer.restore(&rel, &mut input)?
            {
                break;
            }
        }
    }
    Ok(!missing_resources(root)?)
}

fn replay_required(
    root: &Path,
    current: &State,
    force: bool,
    sources: &[PathBuf],
    progress: &Progress,
) -> Result<bool> {
    if current.build == 0 {
        return Ok(false);
    }
    if let Some(first) = current.pending {
        return Ok(first <= current.build);
    }
    if force && missing_resources(root)? {
        return Ok(!restore_local(root, sources, progress)?);
    }
    Ok(force)
}

pub(super) fn plan(root: PathBuf, source: &str) -> Result<Plan> {
    plan_for(root, source, false, &[], &Progress::default())
}

pub(super) fn plan_for(
    root: PathBuf,
    source: &str,
    force: bool,
    sources: &[PathBuf],
    progress: &Progress,
) -> Result<Plan> {
    let current = state(&root, source)?;
    let replay = replay_required(&root, &current, force, sources, progress)?;
    if source == DREAMS_SOURCE {
        return vanadreams::plan(root, current, replay);
    }
    if source.is_empty() {
        let have = if replay { 0 } else { current.build };
        let doc: Feed = fetch(&format!("{API}/install-game"))?;
        ensure!(doc.latest_version >= current.build, "This update would downgrade HorizonXI");
        let after = if have == 0 { doc.install_data.base_game_version } else { have };
        let updates = fetch(&format!("{API}/update-game?ver={after}"))?;
        let items = horizon_chain(doc, updates, have)?;
        if items.is_empty() {
            validate_game(&root, true)?;
        }
        return Ok(Plan {
            root,
            current,
            name: "HorizonXI".into(),
            server: String::new(),
            catalogue: String::new(),
            items,
        });
    }
    profile_plan(root, current, fetch(source)?, replay)
}

/// Read and validate a discovery URL once, then show the exact plan awaiting approval.
pub(super) fn from_url(base: PathBuf, source: &str) -> Result<(crate::config::ServerProfile, Plan)> {
    import_profile(base, source, fetch(source)?)
}

fn import_profile(base: PathBuf, source: &str, p: Profile) -> Result<(crate::config::ServerProfile, Plan)> {
    let profile =
        crate::config::ServerProfile::new(&p.name, &p.server, 54231, 54230, 54001).map_err(anyhow::Error::msg)?;
    ensure!(profile.host != crate::config::RETIRED_HOST, "This server is no longer supported");
    ensure!(
        !matches!(
            profile.host.as_str(),
            super::server_picker::HORIZON
                | super::distribution::CAT
                | crate::config::OLD_CATSEYE
                | DREAMS
                | super::distribution::overlay::PHOENIX
                | super::distribution::overlay::SUPERNOVA
        ),
        "Use the built-in server entry"
    );
    let root = base.join(profile.key().replace(':', "_"));
    let current = state(&root, source)?;
    let replay = replay_required(&root, &current, false, &[], &Progress::default())?;
    let plan = profile_plan(root, current, p, replay)?;
    plan.check_host(&profile.host)?;
    Ok((profile, plan))
}

fn profile_plan(root: PathBuf, current: State, p: Profile, replay: bool) -> Result<Plan> {
    let have = current.build;
    ensure!(
        p.format == 1
            && !p.server.is_empty()
            && p.server.len() <= 253
            && p.server.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)),
        "Invalid server profile"
    );
    ensure!(
        current.server.is_empty() || current.server.eq_ignore_ascii_case(&p.server),
        "The profile changed login hosts. Choose a new folder."
    );
    ensure!(!p.archives.is_empty() && p.archives.len() <= 512, "Invalid number of archives");
    let mut previous = 0;
    for a in &p.archives {
        ensure!(a.build == previous + 1 && a.valid_zip(), "Invalid ZIP manifest");
        previous = a.build;
    }
    ensure!(previous >= have, "This profile would downgrade the install");
    let have = if replay { 0 } else { have };
    let items: Vec<_> = p.archives.into_iter().filter(|a| a.build > have).collect();
    if items.is_empty() {
        validate_game(&root, false)?;
    }
    Ok(Plan { root, current, name: p.name, server: p.server, catalogue: p.catalogue, items })
}

impl Plan {
    pub(super) fn is_torrent(&self) -> bool {
        self.current.source.is_empty()
    }

    pub(super) fn is_repair(&self) -> bool {
        self.items
            .first()
            .is_some_and(|item| item.build <= self.current.build && (item.build == 1 || self.is_torrent()))
    }

    pub(super) fn folder(&self) -> PathBuf {
        self.root.join("SquareEnix")
    }
    pub(super) fn check_host(&self, host: &str) -> Result<()> {
        let expected = if self.current.source.is_empty() { super::server_picker::HORIZON } else { &self.server };
        ensure!(expected.eq_ignore_ascii_case(host), "These files are for {expected}, not {host}.");
        Ok(())
    }
    pub(super) fn update(&self) -> Option<String> {
        self.items.last().map(|last| {
            format!(
                "{}  /  {}  /  {:.1} MB",
                self.name,
                last.version,
                self.items.iter().map(|a| a.size).sum::<u64>() as f64 / 1e6
            )
        })
    }
    pub(super) fn catalogue(&self) -> &str {
        &self.catalogue
    }
}

pub(super) fn installed_source(game_dir: &Path) -> Option<String> {
    let root = game_dir.parent()?;
    if root.join(MARK).is_file() {
        return Some(String::new());
    }
    read_state(&root.join(OTHER)).map(|s| s.source)
}

pub(super) fn pending(game_dir: &Path) -> bool {
    game_dir.parent().is_some_and(|root| {
        [MARK, OTHER].iter().any(|name| read_state(&root.join(name)).is_some_and(|s| s.pending.is_some()))
    })
}

/// Version recorded by the last completed download. Imported folders have no version marker.
pub(super) fn installation_label(dir: &Path) -> String {
    let state = dir.parent().and_then(|root| read_state(&root.join(MARK)).or_else(|| read_state(&root.join(OTHER))));
    match state {
        Some(s) if s.pending.is_some() => "Update incomplete".into(),
        Some(s) if s.source == "catseye:main" => "CatsEyeXI main".into(),
        Some(s) if s.source == "phoenix:era-dats" => "Phoenix era DATs".into(),
        Some(s) if s.source == "supernova:dats" => "Supernova DATs".into(),
        Some(s) if s.source == "local" => "Local snapshot".into(),
        Some(s) if !s.version.trim().is_empty() => format!("Version {}", s.version),
        Some(s) => format!("Build {}", s.build),
        None => "Local files".into(),
    }
}

fn matches_owner(s: &State, server: &str) -> bool {
    s.server.is_empty()
        || s.server.eq_ignore_ascii_case(server)
        || (s.source == "catseye:main"
            && s.server == crate::config::OLD_CATSEYE
            && server.eq_ignore_ascii_case(super::distribution::CAT))
}

/// Older ZIP markers only identify the source. New installs also remember the declared login host.
pub(crate) fn check_owner(dir: &Path, server: &str) -> Result<(), String> {
    let Some(root) = dir.parent() else { return Ok(()) };
    let horizon = server.eq_ignore_ascii_case(super::server_picker::HORIZON);
    let other = root.join(OTHER);
    let mismatch = other.is_file()
        && read_state(&other).is_none_or(|s| {
            super::is_playonline(server)
                || (horizon && (s.source != "local" || s.server.is_empty()))
                || !matches_owner(&s, server)
        });
    if (root.join(MARK).is_file() && !horizon) || mismatch {
        return Err("That installation belongs to another server.".into());
    }
    Ok(())
}

fn validate_game(root: &Path, horizon: bool) -> Result<()> {
    let game = root.join(GAME);
    let index = crate::dat::DatIndex::open_stock(&game)?;
    let dll = fs::read(crate::dat::ffximain(&game))?;
    ensure!(
        super::textcmd::supports_basic_commands(&dll),
        "Unrecognized command layout. Keep this installation separate until the client supports it."
    );
    if horizon {
        ensure!(index.path(7025).is_some_and(|p| p.is_file()), "Missing English emote resource 7025");
    }
    Ok(())
}

fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && !s.ends_with(['.', ' '])
        && !s.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        && !s.chars().any(char::is_control)
}

fn selected(raw: &str) -> Result<Option<PathBuf>> {
    let name = raw.replace('\\', "/");
    let mut parts: Vec<_> = name.trim_end_matches('/').split('/').collect();
    ensure!(parts.iter().all(|p| safe_name(p)), "Unsafe archive path");
    if matches!(parts[0], "HorizonXI" | "patch2.1") {
        parts.remove(0);
    }
    let mut out = PathBuf::new();
    match parts.as_slice() {
        ["SquareEnix", "FINAL FANTASY XI", first, ..] => {
            let low = name.to_ascii_lowercase();
            if matches!(first.to_ascii_lowercase().as_str(), "user" | "vana-client" | "temp" | "screenshots")
                || low.ends_with(".exe")
                || (low.ends_with(".dll") && !low.ends_with("/ffximain.dll"))
            {
                return Ok(None);
            }
        }
        ["SquareEnix", "PlayOnlineViewer", "data", "dic", _, ..] | ["config", "pivot", "pivot.ini"] => {}
        ["polplugins", "DATs" | "pivot", _, _, ..]
            if [".dat", ".bgw", ".spw"].iter().any(|s| name.to_ascii_lowercase().ends_with(s)) =>
        {
            parts[1] = "DATs";
        }
        _ => return Ok(None),
    }
    for (i, p) in parts.iter().enumerate() {
        if parts[0] == "SquareEnix" && parts[1] == "FINAL FANTASY XI" {
            if (i == 2 && p.to_ascii_uppercase().starts_with("ROM")) || p.to_ascii_lowercase().ends_with(".dat") {
                out.push(p.to_ascii_uppercase());
                continue;
            }
            if p.eq_ignore_ascii_case("ffximain.dll") {
                out.push("FFXiMain.dll");
                continue;
            }
        }
        out.push(p);
    }
    Ok(Some(out))
}

pub(super) fn checked(root: &Path, rel: &Path) -> Result<PathBuf> {
    let mut p = root.to_owned();
    for c in rel.components() {
        ensure!(matches!(c, std::path::Component::Normal(_)), "Unexpected path");
        p.push(c);
        ensure!(!p.is_symlink(), "Linked destination");
    }
    Ok(p)
}

pub(super) fn atomic(root: &Path, rel: &Path, input: &mut (impl Read + ?Sized)) -> Result<()> {
    let dest = checked(root, rel)?;
    fs::create_dir_all(dest.parent().unwrap())?;
    let tmp = root.join(".vana-write");
    ensure!(!tmp.is_symlink(), "Linked staging file");
    let mut f = fs::File::create(&tmp)?;
    io::copy(input, &mut f)?;
    drop(f);
    fs::rename(tmp, dest)?;
    Ok(())
}

pub(super) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(45)))
        .timeout_recv_body(Some(Duration::from_secs(90)))
        .build()
        .into()
}

fn tree(root: &Path, dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let p = checked(root, dir)?;
    if !p.exists() {
        return Ok(());
    }
    ensure!(dir.components().count() < 20, "Too many directories");
    for entry in fs::read_dir(p)? {
        let entry = entry?;
        let rel = dir.join(entry.file_name());
        let ty = entry.file_type()?;
        if ty.is_dir() {
            tree(root, &rel, files)?
        } else if ty.is_file() {
            files.push(rel)
        } else {
            bail!("Unexpected link in asset folder")
        }
    }
    Ok(())
}

/// XIPivot redirects individual music tracks and numbered DATs only.
fn overlay(rel: &Path) -> Option<PathBuf> {
    let mut it = rel.iter();
    let base = it.next()?.to_str()?.to_ascii_lowercase();
    let suffix = |prefix: &str| {
        base.strip_prefix(prefix)
            .is_some_and(|s| matches!(s, "" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "10"))
    };
    let mut target = PathBuf::from(GAME);
    if suffix("rom") {
        let dir = it.next()?.to_str()?;
        let name = it.next()?.to_str()?.to_ascii_uppercase();
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
        if it.next().is_some() || !digits(dir) || !digits(name.strip_suffix(".DAT")?) {
            return None;
        }
        target.push(base.to_ascii_uppercase());
        target.push(dir);
        target.push(name);
    } else if suffix("sound") {
        if !matches!(rel.extension()?.to_str()?.to_ascii_lowercase().as_str(), "bgw" | "spw")
            || !rel.iter().all(|s| s.to_str().is_some_and(safe_name))
        {
            return None;
        }
        target.push(rel);
    } else {
        return None;
    }
    Some(target)
}

fn valid_overlay(path: &Path) -> bool {
    path.strip_prefix(GAME).ok().and_then(overlay).as_deref() == Some(path)
}

fn restore(root: &Path, writer: &mut Writer) -> Result<()> {
    let added = checked(root, Path::new(".added.json"))?;
    if added.exists() {
        for rel in serde_json::from_slice::<Vec<PathBuf>>(&fs::read(&added)?)? {
            ensure!(valid_overlay(&rel), "Unknown overlay target");
            writer.forget(rel.strip_prefix(GAME)?);
            let p = checked(root, &rel)?;
            if p.is_file() {
                fs::remove_file(p)?;
            }
        }
    }
    let mut saved = vec![];
    tree(root, Path::new(".stock"), &mut saved)?;
    for file in &saved {
        let target = file.strip_prefix(".stock")?;
        ensure!(valid_overlay(target), "Unknown stock file");
        install_file(root, target, &mut fs::File::open(checked(root, file)?)?, writer)?;
    }
    if added.exists() || !saved.is_empty() {
        writer.commit()?;
        for file in saved {
            fs::remove_file(checked(root, &file)?)?;
        }
        if added.exists() {
            fs::remove_file(added)?;
        }
    }
    Ok(())
}

pub(super) fn install_file(root: &Path, rel: &Path, input: &mut impl Read, writer: &mut Writer) -> Result<()> {
    if let Ok(name) = rel.strip_prefix(GAME)
        && writer.put(name, input)?
    {
        return Ok(());
    }
    atomic(root, rel, input)
}

fn apply_overlays(root: &Path, writer: &mut Writer) -> Result<usize> {
    let cfg = checked(root, Path::new("config/pivot/pivot.ini"))?;
    if !cfg.exists() {
        return Ok(0);
    }
    let mut order = BTreeMap::new();
    let mut active = false;
    for line in fs::read_to_string(cfg)?.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('[') {
            active = line.eq_ignore_ascii_case("[overlays]");
        } else if active && let Some((key, name)) = line.split_once('=') {
            order.insert(key.trim().parse::<usize>()?, name.trim().to_ascii_lowercase());
        }
    }
    let prefix = Path::new("polplugins/DATs");
    let mut files = vec![];
    tree(root, prefix, &mut files)?;
    files.sort();
    let mut targets = BTreeMap::new();
    for name in order.values() {
        for file in &files {
            let rel = file.strip_prefix(prefix)?;
            let Some(group) = rel.iter().next() else { continue };
            if group.eq_ignore_ascii_case(name)
                && let Some(dest) = overlay(rel.strip_prefix(group)?)
            {
                targets.entry(dest).or_insert(file);
            }
        }
    }
    let mut added = vec![];
    for dest in targets.keys() {
        if writer.lookup(dest.strip_prefix(GAME)?).is_none() && !checked(root, dest)?.exists() {
            added.push(dest.to_string_lossy().replace('\\', "/"));
        }
    }
    atomic(root, Path::new(".added.json"), &mut serde_json::to_vec(&added)?.as_slice())?;
    for (dest, src) in &targets {
        let orig = writer.lookup(dest.strip_prefix(GAME)?).unwrap_or(checked(root, dest)?);
        if orig.is_file() {
            atomic(root, &Path::new(".stock").join(dest), &mut fs::File::open(orig)?)?
        }
        install_file(root, dest, &mut fs::File::open(checked(root, src)?)?, writer)?;
    }
    Ok(targets.len())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Step {
    #[default]
    Idle,
    Checking,
    ShareBase,
    Remove,
    Manifest,
    Compare,
    Changes,
    Verify,
    Archive,
    Extract,
    Validate,
    Cleanup,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Transfer {
    pub step: Step,
    pub done: u64,
    pub total: u64,
    pub package: usize,
    pub packages: usize,
    offset: u64,
}

#[derive(Default)]
pub(super) struct Progress {
    pub(super) transfer: Mutex<Transfer>,
    /// A base is available as a fallback but is not part of the current plan.
    pub(super) deferred_base: AtomicBool,
    pub(super) cancel: AtomicBool,
    pub(super) message: Mutex<String>,
}
impl Progress {
    pub(super) fn checking_updates(&self) -> bool {
        self.transfer.lock().unwrap().step == Step::Checking
    }

    pub(super) fn check(&self) -> Result<()> {
        ensure!(!self.cancel.load(Ordering::Relaxed), "Stopped. Check again to resume before playing.");
        Ok(())
    }
    pub(super) fn note(&self, text: String) {
        *self.message.lock().unwrap() = text;
    }
    pub(super) fn report(&self, step: Step, done: u64, total: u64, text: String) {
        let mut t = self.transfer.lock().unwrap();
        // File workers can finish out of order.
        if t.step == step && done < t.done && total == t.total {
            return;
        }
        if t.step != step {
            *t = Transfer::default();
        }
        *t = Transfer { step, done, total, ..*t };
        self.note(text);
    }

    fn package(&self, index: usize, count: usize) {
        let mut t = self.transfer.lock().unwrap();
        t.package = index;
        t.packages = count;
        t.offset = t.done;
    }

    fn bytes(&self, a: &Archive, n: u64) {
        let t = *self.transfer.lock().unwrap();
        let done = t.offset + n.min(a.size);
        self.report(
            Step::Archive,
            done,
            t.total,
            format!("{}   {} / {} MB", a.version, done / 1_000_000, t.total / 1_000_000),
        );
    }
}

fn save(root: &Path, s: &State) -> Result<()> {
    let file = if s.source.is_empty() { MARK } else { OTHER };
    atomic(root, Path::new(file), &mut serde_json::to_vec(s)?.as_slice())
}

/// New providers share the same ownership and interrupted-install checks as archives.
pub(super) fn managed_install(
    root: &Path,
    host: &str,
    source: &str,
    version: &str,
    write: impl FnOnce() -> Result<()>,
) -> Result<PathBuf> {
    let mut state = state(root, source)?;
    ensure!(matches_owner(&state, host), "Server folder in use");
    #[cfg(target_os = "android")]
    let _storage = super::server_picker::changing_files(root);
    fs::create_dir_all(root)?;
    state.server = host.into();
    state.pending = Some(1);
    save(root, &state)?;
    write()?;
    validate_game(root, false)?;
    state.pending = None;
    state.build = 1;
    state.version = version.to_owned();
    save(root, &state)?;
    crate::dat::dll_files_changed();
    Ok(root.join("SquareEnix"))
}

pub(super) fn installed_revision(root: &Path, host: &str, source: &str) -> Result<Option<String>> {
    let s = state(root, source)?;
    ensure!(matches_owner(&s, host), "Server folder in use");
    Ok((s.build != 0 && s.pending.is_none()).then_some(s.version))
}

pub(super) fn current_revision(root: &Path, host: &str, source: &str, revision: &str) -> Result<bool> {
    Ok(installed_revision(root, host, source)?.as_deref() == Some(revision) && !missing_startup_files(root)?)
}

/// A new feed timestamp can describe exactly the files already installed.
pub(super) fn acknowledge_revision(root: &Path, host: &str, source: &str, old: &str, revision: &str) -> Result<()> {
    let mut s = state(root, source)?;
    ensure!(
        matches_owner(&s, host) && s.build != 0 && s.pending.is_none() && s.version == old,
        "Installation changed during update check"
    );
    s.version = revision.to_owned();
    save(root, &s)
}

struct Package {
    path: PathBuf,
    entries: Vec<(usize, PathBuf, u64)>,
    deletes: Vec<PathBuf>,
}

fn inspect(path: PathBuf, a: &Archive, progress: &Progress) -> Result<Package> {
    let zip = zip::ZipArchive::new(std::io::BufReader::new(fs::File::open(&path)?))?;
    let mut seen = HashSet::new();
    let mut entries = vec![];
    let mut total = 0u64;
    ensure!(zip.len() <= 250_000, "Too many entries");
    for i in 0..zip.len() {
        progress.check()?;
        // The central directory has all the metadata needed for validation.
        // Opening a decoder here would seek through the whole archive twice.
        let file = zip.by_index_data(i)?;
        ensure!(!file.is_symlink(), "Unexpected ZIP link");
        if file.is_dir() {
            continue;
        }
        let name = file.name()?;
        let rooted;
        let raw = if let Some(prefix) = a.prefix {
            rooted = format!("{prefix}/{name}");
            &rooted[..]
        } else {
            &name[..]
        };
        if let Some(rel) = selected(raw)? {
            ensure!(seen.insert(rel.to_string_lossy().to_ascii_lowercase()), "Duplicate game file");
            total = total.saturating_add(file.size());
            ensure!(total <= 64_000_000_000, "Archive is too large");
            entries.push((i, rel, file.size()));
        }
    }
    ensure!(!entries.is_empty(), "No supported game files");
    let mut deletes = vec![];
    for d in &a.delete {
        if let Some(rel) = selected(d)? {
            deletes.push(rel);
        }
    }
    progress.check()?;
    Ok(Package { path, entries, deletes })
}

/// Later builds replace earlier files. Keep deletions ordered, but don't
/// decompress a version that no longer survives in the final installation.
fn plan_files(packages: &mut [Package]) -> (u64, u64) {
    let mut replaced = HashSet::new();
    let (mut files, mut bytes) = (0u64, 0u64);
    for p in packages.iter_mut().rev() {
        replaced.extend(p.deletes.iter().cloned());
        p.entries.retain(|(_, path, size)| {
            if !replaced.insert(path.clone()) {
                return false;
            }
            files += 1;
            bytes += size;
            true
        });
    }
    (files, bytes)
}

fn extract(
    root: &Path,
    package: Package,
    writer: &mut Writer,
    progress: &Progress,
    mut report: impl FnMut(),
) -> Result<()> {
    let Package { path, entries, deletes } = package;
    let mut zip = zip::ZipArchive::new(io::BufReader::new(fs::File::open(path)?))?;
    // Overlap decompression with storage without sharing a ZIP cursor, staging
    // file or index between writers. Large entries stream directly as before.
    for group in entries.chunk_by(|a, b| (a.2 <= library::BUFFERED_DAT) == (b.2 <= library::BUFFERED_DAT)) {
        if group.len() < 32 || group[0].2 > library::BUFFERED_DAT {
            for (index, rel, _) in group {
                progress.check()?;
                install_file(root, rel, &mut zip.by_index(*index)?, writer)?;
                report();
            }
            continue;
        }
        std::thread::scope(|scope| -> Result<()> {
            let (send, receive) = std::sync::mpsc::sync_channel(2);
            let archive = &mut zip;
            let reader = scope.spawn(move || -> Result<()> {
                for (index, rel, size) in group {
                    progress.check()?;
                    let mut bytes = Vec::with_capacity(*size as usize);
                    archive.by_index(*index)?.take(size + 1).read_to_end(&mut bytes)?;
                    ensure!(bytes.len() as u64 == *size, "Unexpected ZIP entry size");
                    if send.send((rel, bytes)).is_err() {
                        break;
                    }
                }
                Ok(())
            });
            for (rel, bytes) in receive {
                progress.check()?;
                install_file(root, rel, &mut bytes.as_slice(), writer)?;
                report();
            }
            reader.join().map_err(|_| anyhow::anyhow!("Archive reader stopped"))?
        })?;
    }
    for rel in deletes {
        progress.check()?;
        if let Ok(name) = rel.strip_prefix(GAME) {
            writer.forget(name);
        }
        let file = checked(root, &rel)?;
        if file.exists() {
            fs::remove_file(file)?;
        }
    }
    Ok(())
}

fn install_packages(root: &Path, packages: Vec<Package>, total: u64, progress: &Progress) -> Result<()> {
    let mut writer = Writer::open(root)?;
    restore(root, &mut writer)?;
    let count = packages.len();
    let mut done = 0;
    progress.report(Step::Extract, done, total, "Installing game files".into());
    for (index, package) in packages.into_iter().enumerate() {
        progress.package(index, count);
        extract(root, package, &mut writer, progress, || {
            done += 1;
            progress.report(Step::Extract, done, total, format!("{done} / {total} files"));
        })?;
    }
    progress.check()?;
    progress.note("Applying server overlays".into());
    apply_overlays(root, &mut writer)?;
    writer.finish()?;
    progress.check()?;
    progress.report(Step::Validate, 0, 0, "Checking file tables and game resources".into());
    for key in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
        ensure!(checked(root, &Path::new(GAME).join(key))?.metadata()?.len() > 0, "Missing {key}");
    }
    Ok(())
}

#[cfg(test)]
fn unpack(root: &Path, path: &Path, a: &Archive, progress: &Progress) -> Result<()> {
    let mut packages = vec![inspect(path.into(), a, progress)?];
    let (count, _) = plan_files(&mut packages);
    install_packages(root, packages, count, progress)
}

fn copy_zip(
    mut stream: impl Read,
    mut file: impl Write,
    a: &Archive,
    progress: &Progress,
    downloading: bool,
) -> Result<bool> {
    use ring::digest;
    let mut total = 0;
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut buf = vec![0; 256 * 1024];
    loop {
        progress.check()?;
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure!(total <= a.size, "ZIP exceeds advertised size");
        hash.update(&buf[..n]);
        file.write_all(&buf[..n])?;
        if downloading {
            progress.bytes(a, total);
        }
    }
    Ok(total == a.size && hex::encode(hash.finish()).eq_ignore_ascii_case(&a.sha256))
}

fn https_zip(a: &Archive, path: &Path, progress: &Progress) -> Result<()> {
    let mut response = agent().get(&a.url).call()?;
    ensure!(
        copy_zip(response.body_mut().as_reader(), fs::File::create(path)?, a, progress, true)?,
        "ZIP length or SHA-256 mismatch"
    );
    Ok(())
}

const META: &str = ".vana.torrent";

#[cfg(target_os = "android")]
fn torrent(a: &Archive, path: &Path, progress: &Progress) -> Result<()> {
    use librqbit::{AddTorrent, AddTorrentOptions, DhtSessionConfig, Session, SessionOptions};
    let dir = path.parent().context("Missing ZIP directory")?;
    let metadata = checked(dir, Path::new(META))?;
    // A magnet normally needs peers to supply the piece hashes. Reuse only
    // metadata matching the current feed, then let rqbit check every piece.
    let cached =
        metadata.metadata().ok().filter(|m| m.len() <= 16 * 1024 * 1024).and_then(|_| fs::read(&metadata).ok()).filter(
            |bytes| {
                librqbit::torrent_from_bytes(bytes).is_ok_and(|meta| {
                    let hash = meta.info_hash.as_string();
                    a.url
                        .trim_start_matches("magnet:?")
                        .split('&')
                        .filter_map(|s| s.strip_prefix("xt=urn:btih:"))
                        .any(|id| id.eq_ignore_ascii_case(&hash))
                })
            },
        );
    crate::android_fs::init_tracker_tls().context("Could not prepare Android certificate checks for trackers")?;
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?.block_on(async {
        let opts = SessionOptions {
            dht: Some(DhtSessionConfig { persistence: None, ..Default::default() }),
            disable_upload: true,
            disable_local_service_discovery: true,
            ..Default::default()
        };
        let session = Session::new_with_opts(dir.to_owned(), opts).await?;
        let download = async {
            let task = session.add_torrent(
                cached.map_or_else(|| AddTorrent::from_url(a.url.as_str()), AddTorrent::from_bytes),
                Some(AddTorrentOptions { overwrite: true, ..Default::default() }),
            );
            let added =
                tokio::time::timeout(Duration::from_secs(180), task).await.context("No metadata from peers")??;
            let handle = added.into_handle().context("Torrent did not start")?;
            let bytes = handle.with_metadata(|m| m.torrent_bytes.clone())?;
            atomic(dir, Path::new(META), &mut bytes.as_ref())?;
            let mut last = (0, std::time::Instant::now());
            loop {
                let stats = handle.stats();
                if let Some(e) = stats.error {
                    bail!("{e}")
                }
                progress.bytes(a, stats.progress_bytes);
                if stats.finished {
                    break;
                }
                if stats.progress_bytes != last.0 {
                    last = (stats.progress_bytes, std::time::Instant::now());
                }
                ensure!(last.1.elapsed() < Duration::from_secs(600), "Peer transfer stalled. Check again later.");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Ok::<_, anyhow::Error>(())
        };
        let stopped = async {
            while progress.check().is_ok() {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            progress.check()
        };
        let result = tokio::select! {r=download=>r,r=stopped=>r};
        session.stop().await;
        result
    })?;
    Ok(())
}

impl Archive {
    fn valid_zip(&self) -> bool {
        self.size > 0
            && self.size < 64_000_000_000
            && self.url.starts_with("https://")
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|c| c.is_ascii_hexdigit())
    }

    fn path(&self, root: &Path) -> Result<PathBuf> {
        let name = if self.sha256.is_empty() {
            self.url
                .trim_start_matches("magnet:?")
                .split('&')
                .find_map(|s| s.strip_prefix("dn="))
                .context("Missing ZIP name")?
        } else {
            "profile.zip"
        };
        checked(root, &Path::new(".downloads").join(self.build.to_string()).join(name))
    }
}

pub(super) fn require_space(free: u64, needed: u64) -> Result<()> {
    ensure!(free >= needed, "Not enough space. Free at least {} MB and retry.", (needed - free).div_ceil(1_000_000));
    Ok(())
}

fn run_install(
    mut plan: Plan,
    progress: &Progress,
    available: impl Fn(&Path) -> Result<u64>,
    download: impl Fn(&Archive, &Path, &Progress) -> Result<()>,
    verify: impl FnOnce(&Path, bool) -> Result<()>,
) -> Result<(Plan, u64)> {
    let root = &plan.root;
    ensure!(state(root, &plan.current.source)? == plan.current, "Installation changed. Check again.");
    let first = plan.items.first().context("No packages to install")?;
    let last = plan.items.last().unwrap();
    ensure!(
        plan.current
            .pending
            .is_none_or(|b| b == first.build
                || b <= plan.current.build && plan.current.source == DREAMS_SOURCE && first.build == 1),
        "Different pending update"
    );
    #[cfg(target_os = "android")]
    let _storage = super::server_picker::changing_files(root);
    fs::create_dir_all(root)?;
    progress.check()?;
    let total: u64 = plan.items.iter().map(|a| a.size).sum();
    progress.report(Step::Archive, 0, total, "Checking available space".into());
    let mut missing = 0;
    for a in &plan.items {
        let path = a.path(root)?;
        let saved = if path.is_file() { path.metadata()?.len() } else { 0 };
        missing += a.size.saturating_sub(saved);
    }
    require_space(available(root)?, missing)?;

    // One pending marker covers the entire chain. An existing installation
    // stays playable until all archives have arrived and passed inspection.
    let mut next = plan.current.clone();
    next.server.clone_from(&plan.server);
    next.pending = Some(first.build);
    if next.build == 0 {
        save(root, &next)?;
    }
    for (index, a) in plan.items.iter().enumerate() {
        progress.check()?;
        let path = a.path(root)?;
        fs::create_dir_all(path.parent().unwrap())?;
        progress.package(index, plan.items.len());
        progress.note(if path.is_file() {
            format!("Checking saved files for {}", a.version)
        } else {
            format!("Connecting for {}", a.version)
        });
        let saved = !a.sha256.is_empty()
            && path.is_file()
            && path.metadata()?.len() == a.size
            && copy_zip(fs::File::open(&path)?, io::sink(), a, progress, false)?;
        if !saved {
            download(a, &path, progress).with_context(|| format!("Package {} of {}", index + 1, plan.items.len()))?;
        }
        ensure!(path.metadata()?.len() == a.size, "Unexpected archive size");
        progress.bytes(a, a.size);
    }

    progress.check()?;
    progress.report(Step::Extract, 0, 0, "Reading the package list".into());
    let mut packages = Vec::with_capacity(plan.items.len());
    for a in &plan.items {
        packages.push(inspect(a.path(root)?, a, progress)?);
    }
    let (files, unpacked) = plan_files(&mut packages);
    require_space(available(root)?, unpacked)?;
    progress.check()?;
    save(root, &next)?;
    install_packages(root, packages, files, progress)?;
    verify(root, next.source.is_empty())?;
    next.pending = None;
    next.build = last.build;
    next.version.clone_from(&last.version);
    if next.source == DREAMS_SOURCE {
        next.chunks.truncate(first.build as usize - 1);
        next.chunks.extend(plan.items.iter().map(vanadreams::fingerprint));
    }
    save(root, &next)?;
    crate::dat::dll_files_changed();
    plan.current = next;

    progress.report(Step::Cleanup, 0, 0, "Removing installation packages".into());
    let mut removed = 0;
    for a in &plan.items {
        // Only delete this plan's own files. A cleanup error cannot undo a verified install.
        let Ok(path) = a.path(root) else { continue };
        let dir = path.parent().unwrap();
        if path.metadata().is_ok_and(|m| m.len() == a.size) && fs::remove_file(&path).is_ok() {
            removed += a.size;
            if a.sha256.is_empty() {
                let _ = fs::remove_file(dir.join(META));
            }
            let _ = fs::remove_dir(dir);
        }
    }
    let _ = fs::remove_dir(root.join(".downloads"));
    plan.items.clear();
    Ok((plan, removed))
}

#[cfg(target_os = "android")]
pub(super) fn install(plan: Plan, progress: &Progress) -> Result<Plan> {
    let download = if plan.current.source.is_empty() { torrent } else { https_zip };
    let (plan, removed) = run_install(plan, progress, crate::android_fs::usable_space, download, validate_game)?;
    crate::android_fs::installation_finished(removed);
    Ok(plan)
}

#[cfg(not(target_os = "android"))]
pub(super) fn install(plan: Plan, progress: &Progress) -> Result<Plan> {
    let is_torrent = plan.current.source.is_empty();
    let download = |a: &Archive, path: &Path, p: &Progress| -> Result<()> {
        if is_torrent {
            bail!("Torrent installs are not supported on desktop yet.");
        }
        https_zip(a, path, p)
    };
    let (plan, _) = run_install(plan, progress, |_| Ok(u64::MAX), download, validate_game)?;
    Ok(plan)
}

#[cfg(target_os = "android")]
mod view {
    use super::*;
    use crate::client::folder_pick;
    pub enum Choice {
        Stay,
        Back,
        Use(PathBuf),
    }

    pub struct Installer {
        source: Option<String>,
        parent: PathBuf,
        name: String,
        browse: Option<PathBuf>,
        note: String,
        progress: Arc<Progress>,
        task: Option<std::thread::JoinHandle<Result<Plan>>>,
        ready: Option<Plan>,
    }
    impl Installer {
        pub fn new(custom: bool, game: &Path) -> Self {
            let mut parent = folder_pick::storage_root().join("Game");
            let mut name = if custom { "Server-Vana" } else { "HorizonXI-Vana" }.to_owned();
            let mut source = custom.then(String::new);
            if let Some(root) = game.parent()
                && let Some(s) = read_state(&root.join(if custom { OTHER } else { MARK }))
                && let (Some(p), Some(n)) = (root.parent(), root.file_name())
            {
                parent = p.to_owned();
                name = n.to_string_lossy().into_owned();
                if custom {
                    source = Some(s.source);
                }
            }
            Self {
                source,
                parent,
                name,
                browse: None,
                note: String::new(),
                progress: Default::default(),
                task: None,
                ready: None,
            }
        }
        pub fn show(&mut self, ui: &mut egui::Ui) -> Choice {
            if self.task.as_ref().is_some_and(|t| t.is_finished()) {
                let r = self.task.take().unwrap().join().unwrap_or_else(|_| Err(anyhow::anyhow!("Worker stopped")));
                match r {
                    Ok(plan) if !self.progress.cancel.load(Ordering::Relaxed) => self.ready = Some(plan),
                    Ok(_) => self.note = "Stopped. Check again before playing.".into(),
                    Err(e) => self.note = format!("{e:#}"),
                }
            }
            ui.heading(if self.source.is_some() { "Server profile" } else { "HorizonXI" });
            if self.task.is_some() {
                ui.ctx().request_repaint_after(Duration::from_millis(150));
                ui.label(self.progress.message.lock().unwrap().as_str());
                ui.label("Leave Vana open until this finishes.");
                let step = self.progress.transfer.lock().unwrap().step;
                if !matches!(step, Step::Validate | Step::Cleanup) && ui.button("Stop").clicked() {
                    self.progress.cancel.store(true, Ordering::Relaxed);
                }
                return Choice::Stay;
            }
            if let Some(cwd) = self.browse.clone() {
                match folder_pick::browser(ui, &cwd, folder_pick::dir_listing(&cwd)) {
                    folder_pick::BrowserAction::Enter(p) => self.browse = Some(p),
                    folder_pick::BrowserAction::Up => self.browse = Some(folder_pick::go_up(&cwd)),
                    folder_pick::BrowserAction::Use => {
                        self.parent = cwd;
                        self.browse = None;
                    }
                    folder_pick::BrowserAction::Cancel => self.browse = None,
                    _ => {}
                }
                return Choice::Stay;
            }
            if let Some(p) = &self.ready {
                ui.label(format!("{}   {}", p.name, p.server));
                ui.label(p.root.display().to_string());
                if !p.catalogue.is_empty() {
                    ui.label(format!("Optional mod catalogue   {}", p.catalogue));
                }
                if p.current.build > 0 {
                    ui.label(format!("Installed {}   build {}", p.current.version, p.current.build));
                }
                if let Some(last) = p.items.last() {
                    let mb = p.items.iter().map(|a| a.size).sum::<u64>() as f64 / 1e6;
                    ui.label(format!("To {}   {} downloads   {mb:.1} MB", last.version, p.items.len()));
                    if p.current.source.is_empty() {
                        ui.label("Uses BitTorrent. Peers can see your IP address. Uploads are disabled.");
                    } else {
                        ui.label("Only use a profile from a server you trust.");
                    }
                    if ui.button("Download and install").clicked() {
                        let job = self.ready.take().unwrap();
                        self.progress = Default::default();
                        let progress = self.progress.clone();
                        let monitor = crate::client::server_picker::progress::Monitor::archive(
                            progress.clone(),
                            job.current.source.is_empty(),
                        );
                        self.task = Some(monitor.spawn(move || install(job, &progress)));
                        return Choice::Stay;
                    }
                } else if !incomplete(&p.root.join(GAME)) {
                    ui.label(
                        "Up to date. Checked /heal, /yes, /no and /wave. You can return without changing your folder.",
                    );
                    if ui.button("Use these files").clicked() {
                        return Choice::Use(p.root.join("SquareEnix"));
                    }
                } else {
                    ui.label("Incomplete installation. Choose a new folder.");
                }
                if ui.button("Change settings").clicked() {
                    self.ready = None;
                }
            } else {
                if let Some(url) = &mut self.source {
                    ui.label("Server profile URL (HTTPS JSON)");
                    ui.text_edit_singleline(url);
                    if ui.button("Read URL from Download/vana-server.txt").clicked() {
                        match fs::read_to_string(folder_pick::storage_root().join("Download/vana-server.txt")) {
                            Ok(text) => *url = text.trim().to_owned(),
                            Err(e) => self.note = e.to_string(),
                        }
                    }
                }
                ui.label("Install in a separate subfolder");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Choose parent folder").clicked() {
                        self.browse = Some(folder_pick::start_dir(&self.parent));
                    }
                    ui.text_edit_singleline(&mut self.name);
                });
                let root = self.parent.join(&self.name);
                ui.label(root.display().to_string());
                let source = self.source.clone().unwrap_or_default();
                let valid = safe_name(&self.name) && (self.source.is_none() || source.starts_with("https://"));
                if ui.add_enabled(valid, egui::Button::new("Check install and updates")).clicked() {
                    self.note.clear();
                    self.progress = Default::default();
                    self.progress.note("Checking release list…".into());
                    self.task = Some(std::thread::spawn(move || plan(root, &source)));
                    return Choice::Stay;
                }
            }
            if !self.note.is_empty() {
                ui.colored_label(egui::Color32::LIGHT_RED, &self.note);
            }
            if ui.button("Back").clicked() { Choice::Back } else { Choice::Stay }
        }
    }
}
#[cfg(target_os = "android")]
pub use view::{Choice, Installer};

#[cfg(test)]
mod tests {
    #[test]
    fn custom_profile_prompts_before_creating_an_isolated_install() {
        let root = std::env::temp_dir().join(format!("vana-preview-{}", std::process::id()));
        let profile = |host: &str, build: u32| {
            let doc = serde_json::json!({"name":"Island","server":host,"format":1,"archives":[
                {"build":build,"version":"1.0","size":1024,"url":"https://files.example.org/base.zip","sha256":"a".repeat(64)}
            ]});
            super::import_profile(
                root.clone(),
                "https://files.example.org/profile.json",
                serde_json::from_value(doc).unwrap(),
            )
        };
        let (endpoint, plan) = profile("play.example.org", 1).unwrap();
        assert_eq!(endpoint.host, "play.example.org");
        assert_eq!(plan.folder(), root.join("play.example.org/SquareEnix"));
        assert!(plan.update().is_some() && !root.exists());
        assert!(profile("play.example.org", 2).is_err());
        assert!(profile("play.horizonxi.com", 1).is_err());
        assert!(profile("../elsewhere", 1).is_err());
    }
    use super::*;

    #[test]
    fn archive_install_downloads_first_checks_once_and_only_then_cleans_up() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vana-install-batch-{}", std::process::id()));
        let source = "https://example.org/profile.json";
        let mut items = vec![];
        let mut payloads = vec![];
        for build in 1..=2 {
            let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            for name in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
                zip.start_file(format!("{GAME}/{name}"), zip::write::SimpleFileOptions::default())?;
                zip.write_all(&[build])?;
            }
            if build == 1 {
                zip.start_file(format!("{GAME}/ROM/0/1.DAT"), zip::write::SimpleFileOptions::default())?;
                zip.write_all(b"base")?;
            }
            let bytes = zip.finish()?.into_inner();
            items.push(Archive {
                build: build.into(),
                version: build.to_string(),
                size: bytes.len() as u64,
                url: format!("https://example.org/{build}.zip"),
                sha256: hex::encode(ring::digest::digest(&ring::digest::SHA256, &bytes)),
                prefix: None,
                delete: vec![],
            });
            payloads.push(bytes);
        }
        let make_plan = || -> Result<Plan> {
            Ok(Plan {
                root: root.clone(),
                current: state(&root, source)?,
                items: items.clone(),
                server: "example.org".into(),
                name: "Example".into(),
                catalogue: String::new(),
            })
        };
        let total = items[0].size + items[1].size;
        let progress = Progress::default();
        let err = run_install(
            make_plan()?,
            &progress,
            |_| Ok(0),
            |_, _, _| panic!("download before space check"),
            |_, _| panic!("unexpected verification"),
        )
        .err()
        .unwrap();
        assert!(err.to_string().contains("space"));
        assert!(!root.join(OTHER).exists());
        let zip = |n| root.join(format!(".downloads/{n}/profile.zip"));
        let download = |a: &Archive, path: &Path, p: &Progress| -> Result<()> {
            assert!(!root.join(GAME).exists());
            let t = *p.transfer.lock().unwrap();
            assert_eq!((t.step, t.total), (Step::Archive, total));
            assert_eq!(t.done, if a.build == 1 { 0 } else { items[0].size });
            fs::write(path, &payloads[a.build as usize - 1])?;
            Ok(())
        };
        let verify = |dir: &Path, horizon: bool| -> Result<()> {
            assert!(!horizon);
            assert!(zip(1).is_file() && zip(2).is_file());
            assert_eq!(fs::read(dir.join(GAME).join("FFXiMain.dll"))?, [2]);
            assert_eq!(fs::read(dir.join(GAME).join("ROM/0/1.DAT"))?, b"base");
            assert_eq!(state(dir, source)?.pending, Some(1));
            Ok(())
        };
        let space = |_: &Path| Ok(u64::MAX);
        let stopped = Progress::default();
        let result = run_install(
            make_plan()?,
            &stopped,
            space,
            |a, path, p| {
                download(a, path, p)?;
                p.cancel.store(true, Ordering::Relaxed);
                Ok(())
            },
            |_, _| panic!("verified a stopped install"),
        );
        assert!(result.err().unwrap().to_string().contains("Stopped"));
        assert!(zip(1).is_file() && !zip(2).exists() && !root.join(GAME).exists());
        let retry = Progress::default();
        let result = run_install(
            make_plan()?,
            &retry,
            |dir| Ok(if dir.join(".downloads/2/profile.zip").exists() { 0 } else { items[1].size }),
            |a, path, p| {
                assert_eq!(a.build, 2);
                download(a, path, p)
            },
            |_, _| panic!("verified without enough space"),
        );
        assert!(result.err().unwrap().to_string().contains("space"));
        assert!(zip(2).is_file() && !root.join(GAME).exists());
        fs::write(zip(2), vec![0; payloads[1].len()])?;
        let failed = run_install(
            make_plan()?,
            &Progress::default(),
            space,
            |a, path, p| {
                assert_eq!(a.build, 2);
                download(a, path, p)
            },
            |dir, h| {
                verify(dir, h)?;
                bail!("verification failed")
            },
        );
        assert_eq!(failed.err().unwrap().to_string(), "verification failed");
        assert_eq!(state(&root, source)?.build, 0);
        let keep = root.join(".downloads/1/unrelated.zip");
        fs::write(&keep, b"untouched")?;
        let progress = Progress::default();
        let (result, removed) =
            run_install(make_plan()?, &progress, space, |_, _, _| panic!("downloaded a verified ZIP again"), verify)?;
        assert_eq!(removed, total);
        assert_eq!(result.current.build, 2);
        assert!(result.current.pending.is_none() && result.items.is_empty());
        assert_eq!(state(&root, source)?, result.current);
        assert_eq!(progress.transfer.lock().unwrap().step, Step::Cleanup);
        assert!(!zip(1).exists() && !zip(2).exists() && keep.is_file());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn planning_keeps_only_final_writes_and_orders_deletes_before_later_replacements() {
        let file = |s: &str| (0, PathBuf::from(s), 10);
        let mut packages = [
            Package { path: "base".into(), entries: vec![file("a"), file("b"), file("c")], deletes: vec![] },
            Package { path: "patch".into(), entries: vec![file("b")], deletes: vec!["a".into(), "b".into()] },
            Package { path: "latest".into(), entries: vec![file("a")], deletes: vec![] },
        ];
        assert_eq!(plan_files(&mut packages), (2, 20));
        assert_eq!(packages[0].entries, [file("c")]);
        assert!(packages[1].entries.is_empty());
        assert_eq!(packages[1].deletes.len(), 2);
        assert_eq!(packages[2].entries, [file("a")]);
    }

    #[test]
    fn play_skips_the_file_list_only_for_a_matching_complete_revision() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vana-revision-{}", std::process::id()));
        let dir = root.join(GAME);
        fs::create_dir_all(&dir)?;
        for name in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            fs::write(dir.join(name), b"test")?;
        }
        let mut installed = State {
            format: "vana-zip-1".into(),
            build: 1,
            version: "game-1/ashita-2/cexi-ui-3".into(),
            server: "example.org".into(),
            source: "catseye:main".into(),
            ..Default::default()
        };
        save(&root, &installed)?;
        let matches = |revision| current_revision(&root, "example.org", "catseye:main", revision);
        assert!(matches(&installed.version)?);
        assert!(!matches("game-1/ashita-2/cexi-ui-4")?);
        assert!(current_revision(&root, "other.example", "catseye:main", &installed.version).is_err());
        installed.pending = Some(1);
        save(&root, &installed)?;
        assert!(!matches(&installed.version)?);
        installed.pending = None;
        save(&root, &installed)?;
        fs::remove_file(dir.join("FTABLE.DAT"))?;
        assert!(!matches(&installed.version)?);
        fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn normal_update_uses_the_completed_revision_without_walking_the_dat_pool() -> Result<()> {
        let tmp = std::env::temp_dir().join(format!("vana-manifest-trust-{}", std::process::id()));
        let root = tmp.join("Library/profiles/cat");
        fs::create_dir_all(root.join(GAME))?;
        for f in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            fs::write(root.join(GAME).join(f), b"test")?;
        }
        let mut writer = Writer::open(&root)?;
        let rel = Path::new("ROM/0/1.DAT");
        writer.put(rel, &mut &b"abc"[..])?;
        writer.commit()?;
        fs::remove_file(writer.lookup(rel).unwrap())?;
        let mut s = State {
            format: "vana-zip-1".into(),
            source: "catseye:main".into(),
            version: "v1".into(),
            build: 1,
            ..Default::default()
        };
        save(&root, &s)?;
        let cat = super::super::distribution::CAT;
        assert!(current_revision(&root, cat, &s.source, "v1")?);
        assert!(!replay_required(&root, &s, false, &[], &Progress::default())?);
        assert!(replay_required(&root, &s, true, &[], &Progress::default())?);
        s.pending = Some(1);
        save(&root, &s)?;
        assert!(!current_revision(&root, cat, &s.source, "v1")?);
        fs::remove_dir_all(tmp)?;
        Ok(())
    }

    #[test]
    fn manual_repair_replans_the_servers_archives_when_a_shared_dat_disappears() -> Result<()> {
        let scratch = std::env::temp_dir().join(format!("vana-repair-{}", std::process::id()));
        let root = scratch.join("Library/profiles/a.example");
        fs::create_dir_all(root.join(GAME))?;
        for f in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            fs::write(root.join(GAME).join(f), b"test")?;
        }
        let rel = Path::new("ROM/0/2.DAT");
        let mut writer = Writer::open(&root)?;
        writer.put(rel, &mut &b"abc"[..])?;
        writer.commit()?;
        assert!(!missing_resources(&root)?);
        fs::remove_file(writer.lookup(rel).unwrap())?;
        assert!(missing_resources(&root)?);
        let current = State {
            build: 1,
            source: "https://a.example/manifest.json".into(),
            server: "a.example".into(),
            ..Default::default()
        };
        let profile: Profile = serde_json::from_value(serde_json::json!({
        "name":"A", "format":1, "server":"a.example", "archives":[
            {"build":1,"version":"1","size":12,"url":"https://a.example/base.zip","sha256":"a".repeat(64)}
        ]}))?;
        let replay = replay_required(&root, &current, true, &[], &Progress::default())?;
        let result = profile_plan(root.clone(), current, profile, replay);
        fs::remove_dir_all(scratch)?;
        let plan = result?;
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].url, "https://a.example/base.zip");
        assert!(plan.check_host("b.example").is_err());
        Ok(())
    }

    #[test]
    fn repair_uses_only_the_recorded_content_and_preserves_the_source_and_mapping() -> Result<()> {
        let tmp = std::env::temp_dir().join(format!("vana-local-repair-{}", std::process::id()));
        let root = tmp.join("Library/profiles/one");
        let rel = Path::new("ROM2/123/7.DAT");
        let stale = tmp.join("old").join(GAME);
        let good = tmp.join("good").join(GAME);
        fs::create_dir_all(root.join(GAME))?;
        for f in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            fs::write(root.join(GAME).join(f), b"test")?;
        }
        for (src, content) in [(&stale, b"old"), (&good, b"abc")] {
            fs::create_dir_all(src.join("ROM2/123"))?;
            fs::write(src.join(rel), content)?;
        }
        let mut writer = Writer::open(&root)?;
        writer.put(rel, &mut &b"abc"[..])?;
        writer.commit()?;
        let object = writer.lookup(rel).unwrap();
        fs::remove_file(&object)?;
        let progress = Progress::default();
        assert!(!restore_local(&root, std::slice::from_ref(&stale), &progress)?);
        assert!(!object.exists());
        assert!(restore_local(&root, &[stale, good.clone()], &progress)?);
        assert!(!missing_resources(&root)?);
        assert_eq!(fs::read(&object)?, b"abc");
        assert_eq!(fs::read(good.join(rel))?, b"abc");
        assert_eq!(library::Index::open(&root.join(GAME))?.lookup(rel), Some(object));
        fs::remove_dir_all(tmp)?;
        Ok(())
    }

    #[test]
    fn archive_paths_protect_player_data() {
        assert!(selected("SquareEnix/FINAL FANTASY XI/../user").is_err());
        assert!(selected("C:\\temp\\file.dat").is_err());
        for name in ["USER/a/mcr.dat", "vana-client/FFXiMain.dll", "start.exe", "plugin.dll"] {
            assert_eq!(selected(&format!("{GAME}/{name}")).unwrap(), None);
        }
        assert_eq!(
            selected("patch2.1/SquareEnix/FINAL FANTASY XI/rom10/1/2.dat").unwrap(),
            Some(Path::new(GAME).join("ROM10/1/2.DAT"))
        );
        assert!(!valid_overlay(&Path::new(GAME).join("FFXiMain.dll")));
        assert!(!valid_overlay(&Path::new(GAME).join("USER/1/2.DAT")));
        assert!(valid_overlay(&Path::new(GAME).join("ROM/1/2.DAT")));
    }

    #[test]
    fn update_feeds_must_agree() {
        let row = Update {
            version: 22,
            marketing_version: "2.0.3".into(),
            update_zip_name: "HorizonXI-2_0_3.zip".into(),
            update_magnet_link:
                "magnet:?xt=urn:btih:0123456789012345678901234567890123456789&dn=HorizonXI-2_0_3.zip&xl=300".into(),
            delete_files: vec![],
        };
        let doc = || Feed {
            latest_version: 22,
            install_data: Base {
                base_game_version: 21,
                base_game_marketing_version: "2.0.2".into(),
                base_game_magnet_link: String::new(),
                base_zip_name: String::new(),
            },
            update_data: vec![row.clone()],
        };
        assert!(horizon_chain(doc(), vec![], 21).is_err());
        assert_eq!(horizon_chain(doc(), vec![row.clone()], 21).unwrap()[0].build, 22);
        assert!(horizon_chain(doc(), vec![], 22).unwrap().is_empty());
        assert!(horizon_chain(doc(), vec![], 23).is_err());
    }

    #[test]
    fn duplicate_dat_needs_no_staging_file_but_must_still_be_verified() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("vana-reuse-{}", std::process::id()));
        let a = dir.join("Library/profiles/first");
        let b = dir.join("Library/profiles/second");
        fs::create_dir_all(&a)?;
        // The target can read the pool but cannot stage another copy.
        fs::create_dir_all(b.join(".vana-object.tmp"))?;
        let file = Path::new("ROM/1/2.DAT");
        let mut first = Writer::open(&a)?;
        first.put(file, &mut &b"stock"[..])?;
        let shared = first.lookup(file).unwrap();
        let mut second = Writer::open(&b)?;
        let reuse = second.put(file, &mut &b"stock"[..]);
        let linked = second.lookup(file);
        fs::remove_dir(b.join(".vana-object.tmp"))?;
        fs::write(&shared, b"wrong")?;
        let repaired = second.put(file, &mut &b"stock"[..]);
        let restored = fs::read(&shared)?;
        fs::remove_dir_all(dir)?;
        assert!(reuse?);
        assert_eq!(linked, Some(shared));
        assert!(repaired?);
        assert_eq!(restored, b"stock");
        Ok(())
    }

    #[test]
    fn buffered_zip_and_large_streams_keep_order_and_recover_from_a_write_error() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("vana-zip-pipeline-{}", std::process::id()));
        let root = dir.join("Library/profiles/second");
        fs::create_dir_all(root.join(GAME).join("FTABLE.DAT"))?;
        let path = dir.join("files.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path)?);
        let large = vec![7; library::BUFFERED_DAT as usize + 123];
        for name in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            zip.start_file(format!("{GAME}/{name}"), zip::write::SimpleFileOptions::default())?;
            zip.write_all(name.as_bytes())?;
        }
        for i in 0..80u8 {
            zip.start_file(format!("{GAME}/ROM/0/{i}.DAT"), zip::write::SimpleFileOptions::default())?;
            zip.write_all(if i == 40 { &large } else { std::slice::from_ref(&i) })?;
        }
        drop(zip.finish()?);
        let archive = Archive {
            build: 1,
            version: "1".into(),
            size: 1,
            url: String::new(),
            sha256: String::new(),
            prefix: None,
            delete: vec![],
        };
        let progress = Progress::default();
        assert!(unpack(&root, &path, &archive, &progress).is_err());
        assert!(!library::has_index(&root));
        fs::remove_dir(root.join(GAME).join("FTABLE.DAT"))?;
        unpack(&root, &path, &archive, &Progress::default())?;
        let writer = Writer::open(&root)?;
        for i in 0..80u8 {
            let object = writer.lookup(Path::new(&format!("ROM/0/{i}.DAT"))).unwrap();
            let expected: &[u8] = if i == 40 { &large } else { std::slice::from_ref(&i) };
            assert_eq!(fs::read(object)?, expected);
        }
        assert_eq!(fs::read(root.join(GAME).join("FFXiMain.dll"))?, b"FFXiMain.dll");
        assert!(!root.join(".vana-object.tmp").exists());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn extraction_reports_each_success_before_a_failed_file() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("vana-zip-meter-{}", std::process::id()));
        fs::create_dir_all(dir.join(GAME).join("FTABLE.DAT"))?;
        let path = dir.join("files.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path)?);
        for name in ["VTABLE.DAT", "FTABLE.DAT"] {
            zip.start_file(format!("{GAME}/{name}"), zip::write::SimpleFileOptions::default())?;
            zip.write_all(b"fixture")?;
        }
        drop(zip.finish()?);
        let archive = Archive {
            build: 1,
            version: "1".into(),
            size: 1,
            url: String::new(),
            sha256: String::new(),
            prefix: None,
            delete: vec![],
        };
        let progress = Progress::default();
        let failed = unpack(&dir, &path, &archive, &progress);
        let first = fs::read(dir.join(GAME).join("VTABLE.DAT"))?;
        fs::remove_dir_all(dir)?;
        assert_eq!(first, b"fixture");
        assert!(failed.is_err());
        let transfer = progress.transfer.lock().unwrap();
        assert_eq!((transfer.done, transfer.total), (1, 2));
        Ok(())
    }

    #[test]
    fn shared_pivot_restores_stock_without_mutating_the_pool() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("vana-pooled-pivot-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let root = dir.join("Library/profiles/example");
        fs::create_dir_all(root.join(GAME))?;
        let mut writer = Writer::open(&root)?;
        let file = Path::new("ROM/1/2.DAT");
        assert!(writer.put(file, &mut &b"stock"[..])?);
        let stock = writer.lookup(file).unwrap();
        atomic(&root, Path::new("config/pivot/pivot.ini"), &mut &b"[overlays]\n0=First\n"[..])?;
        atomic(&root, Path::new("polplugins/DATs/first/ROM/1/2.DAT"), &mut &b"overlay"[..])?;
        assert_eq!(apply_overlays(&root, &mut writer)?, 1);
        writer.commit()?;
        let mut writer = Writer::open(&root)?;
        assert_eq!(fs::read(writer.lookup(file).unwrap())?, b"overlay");
        assert_eq!(fs::read(&stock)?, b"stock");
        restore(&root, &mut writer)?;
        assert_eq!(Writer::open(&root)?.lookup(file), Some(stock));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn overlays_restore_originals_and_remove_only_new_files() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "vana-overlay-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir(&dir)?;
        let write = |p: &str, data: &[u8]| atomic(&dir, Path::new(p), &mut &data[..]);
        let rel = format!("{GAME}/ROM/1/2.DAT");
        let extra = format!("{GAME}/sound/win/music/data.bgw");
        write(&rel, b"original")?;
        write("config/pivot/pivot.ini", b"[overlays]\n1=Second\n0=First\n")?;
        write("polplugins/DATs/first/ROM/1/2.dat", b"first")?;
        write("polplugins/DATs/second/ROM/1/2.DAT", b"second")?;
        write("polplugins/DATs/second/sound/win/music/data.bgw", b"new")?;
        let mut writer = Writer::open(&dir)?;
        assert_eq!(apply_overlays(&dir, &mut writer)?, 2);
        assert_eq!(fs::read(dir.join(&rel))?, b"first");
        assert!(dir.join(&extra).is_file());
        restore(&dir, &mut writer)?;
        assert_eq!(fs::read(dir.join(&rel))?, b"original");
        assert!(!dir.join(&extra).exists());
        assert!(state(&dir, "").is_err());
        let mut s = State { format: "horizon-vana-1".into(), build: 21, pending: Some(22), ..Default::default() };
        save(&dir, &s)?;
        assert!(managed(&dir.join(GAME)) && incomplete(&dir.join(GAME)));
        s.pending = None;
        save(&dir, &s)?;
        assert!(!incomplete(&dir.join(GAME)));
        assert!(state(&dir, "https://example.invalid/server.json").is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    /// Optional local integration check. The caller supplies their own official archives.
    #[test]
    #[ignore = "needs Horizon archives, network, and a new scratch directory"]
    fn replay_local_archives() -> Result<()> {
        let root = PathBuf::from(std::env::var("VANA_REPLAY_DEST")?);
        let cache = PathBuf::from(std::env::var("VANA_ARCHIVES")?);
        ensure!(!root.exists(), "Requires a new scratch directory");
        let p = plan(root.clone(), "")?;
        let count = p.items.len();
        let (installed, removed) = run_install(
            p,
            &Progress::default(),
            |_| Ok(u64::MAX),
            |_, path, _| {
                let archive = cache.join(path.file_name().unwrap());
                fs::hard_link(&archive, path)?;
                Ok(())
            },
            validate_game,
        )?;
        assert_eq!(state(&root, "")?, installed.current);
        assert!(!root.join(".downloads").exists());
        println!("{count} packages, build {}, {removed} bytes of archives unlinked", installed.current.build);
        Ok(())
    }
}
