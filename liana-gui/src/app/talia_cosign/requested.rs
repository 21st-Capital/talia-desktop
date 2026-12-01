//! Talia: a draft 21st Capital was asked to co-sign keeps that mark (decided
//! 2026-12-01), so its page says so when the client comes back, days later
//! or after a restart, instead of looking as it did before the request.
//!
//! One file for the app, `talia-cosign-requested.json` in its data folder,
//! readable by its owner alone: the drafts' IDs and when each was asked.
//! Never a key, a descriptor or a transaction.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
    str::FromStr,
    sync::RwLock,
};

use liana::miniscript::bitcoin::Txid;
use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "talia-cosign-requested.json";
const VERSION: u32 = 1;

/// The file this run keeps its marks in, once the app has opened a vault.
static PATH: RwLock<Option<PathBuf>> = RwLock::new(None);
/// The drafts asked for, as read at start and marked since.
static REQUESTED: RwLock<BTreeSet<Txid>> = RwLock::new(BTreeSet::new());

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    version: u32,
    /// Each draft's ID, with when it was asked (Unix seconds).
    #[serde(default)]
    requested: BTreeMap<String, i64>,
}

pub fn path_in(datadir: &Path) -> PathBuf {
    datadir.join(FILE_NAME)
}

fn read(path: &Path) -> Result<BTreeMap<String, i64>, String> {
    match std::fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<File>(&raw)
            .map(|file| file.requested)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn write(path: &Path, requested: BTreeMap<String, i64>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&File {
        version: VERSION,
        requested,
    })
    .map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    let write_tmp = || -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.open(&tmp)?;
        out.write_all(text.as_bytes())?;
        out.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write_tmp().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// The drafts the file holds as asked for.
pub fn recorded(path: &Path) -> BTreeSet<Txid> {
    read(path)
        .unwrap_or_default()
        .keys()
        .filter_map(|txid| Txid::from_str(txid).ok())
        .collect()
}

/// Keep `txid` as asked for at `at`. A file that cannot be read is an
/// error: it is not replaced by a shorter one.
pub fn record(path: &Path, txid: Txid, at: i64) -> Result<(), String> {
    let mut requested = read(path)?;
    requested.entry(txid.to_string()).or_insert(at);
    write(path, requested)
}

/// Reads the file into this run, from the app's data folder.
pub fn load(datadir: &crate::dir::LianaDirectory) {
    let path = path_in(datadir.path());
    let recorded = recorded(&path);
    if let Ok(mut kept) = PATH.write() {
        *kept = Some(path);
    }
    if let Ok(mut requested) = REQUESTED.write() {
        requested.extend(recorded);
    }
}

/// 21st Capital was asked to co-sign the draft `txid`: marked for this run,
/// and in the file.
pub fn mark(txid: Txid) {
    if let Ok(mut requested) = REQUESTED.write() {
        requested.insert(txid);
    }
    let Some(path) = PATH.read().ok().and_then(|path| path.clone()) else {
        return;
    };
    if let Err(e) = record(&path, txid, chrono::Utc::now().timestamp()) {
        tracing::warn!("Talia: the co-sign request for {txid} could not be kept: {e}");
    }
}

/// Whether 21st Capital was asked to co-sign the draft `txid`.
pub fn was_requested(txid: &Txid) -> bool {
    REQUESTED
        .read()
        .is_ok_and(|requested| requested.contains(txid))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder of this test's own under the system's.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "talia-cosign-requested-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn txid(n: u8) -> Txid {
        Txid::from_str(&format!("{n:02x}").repeat(32)).unwrap()
    }

    /// A draft asked for stays asked for after a restart, in a file its
    /// owner alone can read; the first time asked is kept.
    #[test]
    fn a_request_survives_a_restart_in_an_owner_only_file() {
        let dir = folder("restart");
        let path = path_in(&dir);
        assert!(recorded(&path).is_empty());
        record(&path, txid(1), 1_800_000_000).unwrap();
        record(&path, txid(2), 1_800_000_100).unwrap();
        record(&path, txid(1), 1_900_000_000).unwrap();
        assert_eq!(recorded(&path), BTreeSet::from([txid(1), txid(2)]));
        assert_eq!(read(&path).unwrap()[&txid(1).to_string()], 1_800_000_000);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file that cannot be read is never replaced by a shorter one.
    #[test]
    fn an_unreadable_file_is_not_written_over() {
        let dir = folder("unreadable");
        let path = path_in(&dir);
        std::fs::write(&path, "not json").unwrap();
        assert!(record(&path, txid(3), 1_800_000_000).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A draft marked in this run reads as asked for; another does not.
    #[test]
    fn a_marked_draft_reads_as_requested() {
        assert!(!was_requested(&txid(4)));
        mark(txid(4));
        assert!(was_requested(&txid(4)));
        assert!(!was_requested(&txid(5)));
    }
}
