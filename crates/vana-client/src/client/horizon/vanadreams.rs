//! Adapt the VanaDreams launcher's ordered, game-relative ZIPs to the shared installer.
//! https://github.com/VanaDreams/vanadreams-ashita/blob/main/launcher/VanadreamsLauncher/Services/ClientInstall.cs
use super::*;

const STATUS: &str = "https://vanadreams.org/api/public/vanadreams/status";
const CLIENT: &str = "https://vanadreams.org/download/client";
const VIEWER: &str = "SquareEnix/PlayOnlineViewer";

#[derive(Deserialize)]
struct Status {
    client_ver: String,
}

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    client_ver: String,
    chunks: Vec<Chunk>,
    chapter_i: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Chunk {
    name: String,
    size: u64,
    sha256: String,
    dest: Option<String>,
}

fn version_parts(v: &str) -> Result<(u32, u32)> {
    let (date, revision) = v.split_once('_').context("Missing VanaDreams version")?;
    ensure!(
        date.len() == 8
            && (1..=8).contains(&revision.len())
            && date.bytes().chain(revision.bytes()).all(|c| c.is_ascii_digit()),
        "Invalid VanaDreams version"
    );
    Ok((date.parse()?, revision.parse()?))
}

pub(super) fn plan(root: PathBuf, current: State, replay: bool) -> Result<Plan> {
    let Status { client_ver } = fetch(STATUS).context("Checking the VanaDreams client version")?;
    version_parts(&client_ver)?;
    let manifest = fetch(&format!("{CLIENT}/{client_ver}/manifest.json")).context("Reading VanaDreams packages")?;
    let items = if replay {
        // An interrupted patch or missing object needs the full override order.
        ensure!(version_parts(&client_ver)? >= version_parts(&current.version)?, "Older VanaDreams client");
        ensure!(matches_owner(&current, DREAMS), "Wrong VanaDreams folder");
        changes(&State::default(), &client_ver, manifest)?
    } else {
        changes(&current, &client_ver, manifest)?
    };
    if items.is_empty() {
        validate_game(&root, false)?;
    }
    Ok(Plan { root, current, items, name: "VanaDreams".into(), server: DREAMS.into(), catalogue: String::new() })
}

pub(super) fn fingerprint(a: &Archive) -> String {
    format!("{}:{}", a.url.rsplit('/').next().unwrap(), a.sha256)
}

fn changes(current: &State, version: &str, manifest: Manifest) -> Result<Vec<Archive>> {
    ensure!(
        manifest.schema == 1 && manifest.client_ver == version && manifest.chapter_i.is_none(),
        "Unsupported VanaDreams package list"
    );
    ensure!(
        matches_owner(current, DREAMS) && current.build as usize == current.chunks.len(),
        "Check the VanaDreams installation folder"
    );
    let release = version_parts(version)?;
    if current.build > 0 {
        ensure!(release >= version_parts(&current.version)?, "VanaDreams would downgrade the installation");
    }
    ensure!(manifest.chunks.len() <= 512, "Too many VanaDreams packages");
    let mut names = HashSet::new();
    let mut items = Vec::new();
    for c in manifest.chunks {
        let name = &c.name;
        ensure!(
            name.len() <= 128
                && name.ends_with(".zip")
                && !name.starts_with('.')
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                && names.insert(name.to_ascii_lowercase()),
            "Invalid VanaDreams ZIP name"
        );
        let prefix = match c.dest.as_deref() {
            None | Some("FINAL FANTASY XI") if !name.starts_with("pol-") => GAME,
            Some("PlayOnlineViewer") if name == "pol-base.zip" => VIEWER,
            Some("PlayOnlineViewer") if name == "pol-viewer.zip" => continue,
            Some(dest) if dest.starts_with("{ashita}/") => continue,
            _ => bail!("Unknown VanaDreams package destination for {name}"),
        };
        let a = Archive {
            build: items.len() as u32 + 1,
            version: version.into(),
            url: format!("{CLIENT}/{version}/{name}"),
            size: c.size,
            sha256: c.sha256.to_ascii_lowercase(),
            prefix: Some(prefix),
            delete: vec![],
        };
        ensure!(a.valid_zip(), "Invalid VanaDreams ZIP details for {name}");
        items.push(a);
    }
    ensure!(items.first().is_some_and(|a| a.url.ends_with("/base.zip")), "Missing VanaDreams base game");
    // Later patches can replace paths in earlier ZIPs. Replay the suffix from the
    // first change so that an unchanged later patch still wins on a shared path.
    ensure!(items.len() >= current.chunks.len(), "VanaDreams package list is incomplete");
    let unchanged = items.iter().zip(&current.chunks).take_while(|(a, old)| fingerprint(a) == **old).count();
    items.drain(..unchanged);
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const VERSION: &str = "30260904_1";
    fn list() -> Value {
        json!({"schema":1,"client_ver":VERSION,"chunks":[
            {"name":"base.zip","size":1,"sha256":"a".repeat(64)},
            {"name":"pol-base.zip","dest":"PlayOnlineViewer","size":2,"sha256":"b".repeat(64)},
            {"name":"pol-viewer.zip","dest":"PlayOnlineViewer","size":1,"sha256":"c".repeat(64)},
            {"name":"boot.zip","dest":"{ashita}/bootloader","size":1,"sha256":"d".repeat(64)},
            {"name":"patch.zip","dest":"FINAL FANTASY XI","size":3,"sha256":"e".repeat(64)}
        ]})
    }

    #[test]
    fn updates_reapply_later_overrides_without_downloading_the_base_again() -> Result<()> {
        let mut m = list();
        let all = changes(&State::default(), VERSION, serde_json::from_value(m.clone())?)?;
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].url, format!("{CLIENT}/{VERSION}/base.zip"));
        assert_eq!(all[1].prefix, Some(VIEWER));
        assert_eq!(all[2].prefix, Some(GAME));
        let installed = State {
            build: 3,
            version: VERSION.into(),
            chunks: all.iter().map(fingerprint).collect(),
            ..Default::default()
        };
        assert!(changes(&installed, VERSION, serde_json::from_value(m.clone())?)?.is_empty());
        m["chunks"][1]["sha256"] = json!("f".repeat(64));
        let delta = changes(&installed, VERSION, serde_json::from_value(m)?)?;
        assert_eq!(delta.iter().map(|a| a.build).collect::<Vec<_>>(), [2, 3]);
        Ok(())
    }

    #[test]
    fn refuses_mismatched_or_unsafe_package_lists() {
        for (path, bad) in [
            ("/client_ver", "30260904_2"),
            ("/chunks/0/name", "../bad.zip"),
            ("/chunks/4/name", "base.zip"),
            ("/chunks/4/sha256", "bad"),
            ("/chunks/4/dest", "../other"),
        ] {
            let mut m = list();
            *m.pointer_mut(path).unwrap() = json!(bad);
            assert!(changes(&State::default(), VERSION, serde_json::from_value(m).unwrap()).is_err(), "{path}");
        }
        assert!(version_parts("30260904_1/other").is_err());
    }

    #[test]
    #[ignore = "Fetches the public status and manifest only"]
    fn live_vanadreams_metadata() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vana-live-{}", std::process::id()));
        let p = super::super::plan(root, DREAMS_SOURCE)?;
        p.check_host(DREAMS)?;
        assert!(p.check_host("other.example").is_err());
        println!("{} packages: {:?}", p.items.len(), p.update());
        Ok(())
    }

    #[test]
    #[ignore = "Set VANA_DREAMS_SAMPLE to the official manifest and sample ZIP folder"]
    fn replay_vanadreams_packages() -> Result<()> {
        let source = PathBuf::from(std::env::var("VANA_DREAMS_SAMPLE")?);
        let mut manifest: Manifest = serde_json::from_slice(&fs::read(source.join("manifest.json"))?)?;
        let version = manifest.client_ver.clone();
        let temp = std::env::temp_dir().join(format!("vana-sample-{}", std::process::id()));
        fs::create_dir(&temp)?;
        let root = temp.join("Library/profiles").join(DREAMS);
        let current = state(&root, DREAMS_SOURCE)?;
        let full = changes(&current, &version, serde_json::from_slice(&fs::read(source.join("manifest.json"))?)?)?;
        println!("{} packages, {} bytes", full.len(), full.iter().map(|a| a.size).sum::<u64>());
        manifest.chunks.retain(|c| source.join(&c.name).is_file());
        let items = changes(&current, &version, manifest)?;
        let plan = Plan {
            root: root.clone(),
            current,
            items,
            name: "VanaDreams".into(),
            server: DREAMS.into(),
            catalogue: String::new(),
        };
        let (done, _) = run_install(
            plan,
            &Progress::default(),
            |_| Ok(u64::MAX),
            |a, path, p| {
                let input = fs::File::open(source.join(a.url.rsplit('/').next().unwrap()))?;
                ensure!(copy_zip(input, fs::File::create(path)?, a, p, true)?, "Mismatched sample ZIP");
                Ok(())
            },
            validate_game,
        )?;
        assert_eq!(state(&root, DREAMS_SOURCE)?, done.current);
        assert!(root.join(VIEWER).join("data/dic").is_dir());
        assert!(root.join(GAME).join("FFXiMain.dll").is_file());
        assert!(!root.join(GAME).join("FFXi.exe").exists());
        assert!(!root.join("ashita").exists());
        fs::remove_dir_all(temp)?;
        Ok(())
    }
}
