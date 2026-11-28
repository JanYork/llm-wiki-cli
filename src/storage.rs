use crate::{
    codegraph,
    error::{AppError, Result},
    scope::StorePath,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(Default, Deserialize, Serialize)]
struct Layer {
    files: u64,
    bytes: u64,
    skipped_links: u64,
}

#[derive(Deserialize)]
struct Baseline {
    schema: String,
    database: PathBuf,
    index: Option<PathBuf>,
    sampled_at: chrono::DateTime<chrono::Utc>,
    layers: BTreeMap<String, Layer>,
}

fn small_json<T: serde::de::DeserializeOwned>(path: &Path, limit: u64) -> Result<T> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(AppError::new(
            "invalid_storage_input",
            "expected a bounded regular JSON file",
        ));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(AppError::new(
            "invalid_storage_input",
            "JSON file exceeded size limit",
        ));
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| AppError::new("invalid_storage_input", e.to_string()))
}

// Take one metadata walk per layer. Never descend through symlinks or open a database.
fn measure(root: &Path, mut regular: impl FnMut(&Path, u64)) -> Result<Layer> {
    let mut layer = Layer::default();
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        if meta.is_symlink() {
            layer.skipped_links += 1;
        } else if meta.is_dir() {
            for entry in fs::read_dir(path)? {
                pending.push(entry?.path());
            }
        } else if meta.is_file() {
            layer.files += 1;
            layer.bytes += meta.len();
            regular(&path, meta.len());
        }
    }
    Ok(layer)
}

fn sidecar(db: &Path, suffix: &str) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

// SQLite's documented native-endian wal-index header (sqlite.org/walformat.html).
// A rotated WAL, partial checkpoint or unsupported VFS can make it unavailable.
fn watermark(db: &Path) -> Option<Value> {
    fn header<const N: usize>(path: &Path) -> Option<[u8; N]> {
        if !fs::symlink_metadata(path).ok()?.is_file() {
            return None;
        }
        let mut bytes = [0; N];
        fs::File::open(path).ok()?.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }
    let shm = sidecar(db, "-shm");
    let index = header::<100>(&shm)?;
    let wal = header::<32>(&sidecar(db, "-wal"))?;
    let word = |i: usize| u32::from_ne_bytes(index[i..i + 4].try_into().unwrap());
    if index[..48] != index[48..96]
        || word(0) != 3_007_000
        || index[12] != 1
        || index[32..40] != wal[16..24]
        || !matches!(&wal[..4], b"\x37\x7f\x06\x82" | b"\x37\x7f\x06\x83")
    {
        return None;
    }
    let (mut a, mut b) = (0u32, 0u32);
    for i in (0..40).step_by(8) {
        a = a.wrapping_add(word(i)).wrapping_add(b);
        b = b.wrapping_add(word(i + 4)).wrapping_add(a);
    }
    let (committed, copied) = (word(16), word(96));
    if (a, b) != (word(40), word(44)) || copied > committed || header::<100>(&shm)? != index {
        return None;
    }
    Some(json!({"source": shm, "committed_frames": committed, "backfilled_frames": copied}))
}

fn database_files(layers: &mut BTreeMap<String, Layer>, prefix: &str, db: &Path) -> Result<()> {
    for (label, suffix) in [("db", ""), ("wal", "-wal"), ("shm", "-shm")] {
        let path = sidecar(db, suffix);
        let layer = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => Layer {
                files: 1,
                bytes: meta.len(),
                skipped_links: 0,
            },
            Ok(_) => {
                return Err(AppError::new(
                    "invalid_storage_path",
                    "database and sidecars must be regular files",
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Layer::default(),
            Err(e) => return Err(e.into()),
        };
        layers.insert(format!("{prefix}_{label}"), layer);
    }
    Ok(())
}

#[derive(Deserialize)]
struct State {
    state: String,
}

pub(crate) fn sample(
    store: &StorePath,
    checkout: Option<&StorePath>,
    since: Option<&Path>,
) -> Result<Value> {
    const SCHEMA: &str = "lwc.storage/v1";
    let root = crate::scope::database_runtime_root(&store.path)?;
    let mut layers = BTreeMap::new();
    database_files(&mut layers, "wiki", &store.path)?;
    let index = if let Some(checkout) = checkout {
        let index = codegraph::index_directory(checkout)?;
        if let Ok(meta) = fs::symlink_metadata(&index)
            && !meta.is_dir()
        {
            return Err(AppError::new(
                "invalid_storage_path",
                "index must be a real directory",
            ));
        }
        database_files(&mut layers, "codegraph", &index.join("codegraph.db"))?;
        let mut others = Layer::default();
        let tree = measure(&index, |path, bytes| {
            if path.parent() == Some(index.as_path())
                && matches!(
                    path.file_name().and_then(|n| n.to_str()),
                    Some("codegraph.db" | "codegraph.db-wal" | "codegraph.db-shm")
                )
            {
                return;
            }
            others.bytes += bytes;
            others.files += 1;
        })?;
        others.skipped_links = tree.skipped_links;
        layers.insert("codegraph_other".into(), others);
        Some(index)
    } else {
        None
    };
    layers.insert(
        "checkpoints".into(),
        measure(&root.join("checkpoints"), |_, _| {})?,
    );
    let work = root.join("work");
    let mut states: BTreeMap<&str, u64> = BTreeMap::new();
    let work_layer = measure(&work, |path, _| {
        if path.file_name().is_some_and(|n| n == "state.json")
            && path.parent().and_then(Path::parent) == Some(work.as_path())
        {
            let label = match small_json::<State>(path, 4 * 1024 * 1024)
                .map(|s| s.state)
                .as_deref()
            {
                Ok("queued") => "queued",
                Ok("running") => "running",
                Ok("succeeded") => "succeeded",
                Ok("failed") => "failed",
                Ok("cancelled") => "cancelled",
                _ => "unknown",
            };
            *states.entry(label).or_default() += 1;
        }
    })?;
    layers.insert("work".into(), work_layer);
    let sampled_at = chrono::Utc::now();
    let comparison = if let Some(path) = since {
        let previous: Baseline = small_json(path, 1024 * 1024)?;
        if previous.schema != SCHEMA
            || previous.database != store.path
            || previous.index != index
            || previous.sampled_at > sampled_at
            || previous.layers.keys().ne(layers.keys())
        {
            return Err(AppError::new(
                "storage_baseline_mismatch",
                "supply an earlier sample of the same database and selected index",
            ));
        }
        let delta = layers
            .iter()
            .map(|(k, v)| {
                (
                    k,
                    i128::from(v.bytes) - i128::from(previous.layers[k].bytes),
                )
            })
            .collect::<BTreeMap<_, _>>();
        Some(json!({"since": previous.sampled_at, "delta_bytes": delta}))
    } else {
        None
    };
    Ok(json!({
        "schema": SCHEMA, "sampled_at": sampled_at, "database": store.path, "index": index,
        "measurement": "logical regular-file bytes (stat), non-atomic sample",
        "layers": layers, "comparison": comparison, "work_states": states,
        "work_state_files": states.values().sum::<u64>(),
        "sqlite": {"wiki_watermark": watermark(&store.path),
            "codegraph_watermark": index.as_ref().and_then(|i| watermark(&i.join("codegraph.db"))),
            "lock_owner": null, "lock_source": "not probed"},
        "retention": {"wiki_db": "authoritative", "wiki_wal": "may contain committed transactions",
            "wiki_shm": "live SQLite coordination", "codegraph_db": "rebuildable from checkout",
            "codegraph_wal": "active index transactions", "codegraph_shm": "live SQLite coordination",
            "codegraph_other": "mixed runtime state and diagnostics", "checkpoints": "recovery material",
            "work": "job history and resumable work"}
    }))
}
