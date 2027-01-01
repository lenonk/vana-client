//! Convert only Vana's managed Square Enix installs. During conversion a base can
//! have indexed and loose files at the same time. DatIndex resolves both.
use super::*;

const PENDING: &str = ".vana-pooling";

pub(crate) fn needs_pooling(root: &Path) -> bool {
    is_base(root) && (!has_index(root) || root.join(PENDING).exists())
}

fn loose_files(game: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for n in 1..=crate::dat::MAX_ROM {
        let rom = if n == 1 { "ROM".to_string() } else { format!("ROM{n}") };
        let dir = game.join(&rom);
        ensure!(!dir.is_symlink(), "Linked ROM directory");
        if !dir.try_exists()? {
            continue;
        }
        for sub in fs::read_dir(dir)? {
            let sub = sub?;
            if !sub.file_type()?.is_dir() {
                continue;
            }
            let relative = Path::new(&rom).join(sub.file_name());
            if !numbered(&relative.join("0.DAT")) {
                continue;
            }
            for entry in fs::read_dir(sub.path())? {
                let entry = entry?;
                let path = relative.join(entry.file_name());
                if numbered(&path) && entry.file_type()?.is_file() {
                    files.push(path);
                }
            }
        }
    }
    Ok(files)
}

/// Checkpoint before releasing originals. A stopped run can repeat the last
/// batch without a second full install or another trip to the patch server.
pub(crate) fn pool_base(root: &Path, mut progress: impl FnMut(usize, usize) -> Result<()>) -> Result<()> {
    ensure!(is_base(root), "Expected a managed Square Enix base");
    if !needs_pooling(root) {
        return Ok(());
    }
    let game = game_path(root);
    let pending = root.join(PENDING);
    ensure!(
        game.is_dir() && !game.is_symlink() && !pending.is_symlink() && !root.join(INDEXED_BASE).is_symlink(),
        "Invalid base directory"
    );
    let mut writer = Writer::open(root)?;
    fs::write(&pending, b"v1")?;
    let files = loose_files(&game)?;
    let mut batch = Vec::new();
    let mut bytes = 0;
    for (i, rel) in files.iter().enumerate() {
        if i % 32 == 0 {
            progress(i, files.len())?;
        }
        let path = game.join(rel);
        let mut file = fs::File::open(&path)?;
        let before = file.metadata()?;
        writer.import_file(rel, &mut file, before.len())?;
        drop(file);
        bytes += before.len();
        batch.push((path, before.len(), before.modified()?));
        if bytes >= 256 << 20 || batch.len() >= 4096 || i + 1 == files.len() {
            writer.commit()?;
            for (path, len, modified) in batch.drain(..) {
                let after = path.symlink_metadata()?;
                ensure!(
                    after.is_file() && after.len() == len && after.modified()? == modified,
                    "Base changed while sharing files"
                );
                fs::remove_file(path)?;
            }
            bytes = 0;
        }
    }
    if files.is_empty() && !has_index(root) {
        writer.commit()?;
    }
    fs::remove_file(pending)?;
    progress(files.len(), files.len())
}

#[test]
fn bad_objects_and_missing_base_indexes_never_release_the_only_copy() -> Result<()> {
    let temp = std::env::temp_dir().join(format!("vana-guard-{}", std::process::id()));
    let home = temp.join("Game/Vana");
    let base = home.join("Bases/retail");
    let owner = home.join("Library/profiles/other");
    let rel = Path::new("ROM/0/1.DAT");
    let game = game_path(&base);
    let bytes = vec![9; BUFFERED_DAT as usize + 1];
    fs::create_dir_all(game.join("ROM/0"))?;
    fs::write(game.join(rel), &bytes)?;
    fs::create_dir_all(game_path(&owner))?;
    let mut server = Writer::open(&owner)?;
    server.put(rel, &mut bytes.as_slice())?;
    server.commit()?;
    let object = server.lookup(rel).unwrap();
    fs::write(&object, b"corrupted")?;
    pool_base(&base, |_, _| Ok(()))?;
    assert_eq!(fs::read(&object)?, bytes);
    assert_eq!(Index::open(&game)?.lookup(rel).as_ref(), Some(&object));
    fs::remove_file(base.join(MANIFEST))?;
    assert!(pool_base(&base, |_, _| Ok(())).is_err());
    server.forget(rel);
    server.finish()?;
    assert_eq!(fs::read(object)?, bytes);
    fs::remove_dir_all(temp)?;
    Ok(())
}
