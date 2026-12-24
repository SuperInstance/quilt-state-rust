//! Generic persistent-state manager.
//!
//! [`StateManager`] is a thin, schema-agnostic wrapper over a state
//! directory. It imposes no structure on the payloads it stores; the
//! components that use it own their own schemas (and gate them with
//! [`check_schema`](crate::check_schema) when they evolve).

use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::io::{append_jsonl, atomic_write_json, atomic_write_jsonl, load_json, load_jsonl};

/// Manages persistent state for a deployment.
///
/// Layout (the names come from the original Quilt project, but the
/// manager is fully generic):
///
/// ```text
/// state_dir/
///     wilson.json      # scored profiles
///     linucb.json      # bandit weights
///     witness.jsonl    # witness events (append-only)
///     cowboy.jsonl     # memory (append-only)
///     bus.jsonl        # event history (append-only)
/// ```
///
/// Construction creates `state_dir` (and any missing parents) if needed.
///
/// # Examples
///
/// ```
/// use quilt_state::StateManager;
///
/// let dir = std::env::temp_dir().join(format!(
///     "quilt-state-doctest-manager-{}",
///     std::process::id()
/// ));
/// let _ = std::fs::remove_dir_all(&dir);
///
/// let sm = StateManager::new(&dir).unwrap();
/// assert!(!sm.exists().unwrap());
///
/// sm.save_json("wilson.json", &serde_json::json!({"schema": 1})).unwrap();
/// assert!(sm.exists().unwrap());
/// assert_eq!(sm.list_files().unwrap(), vec!["wilson.json".to_string()]);
///
/// let _ = std::fs::remove_dir_all(&dir);
/// ```
#[derive(Debug, Clone)]
pub struct StateManager {
    state_dir: PathBuf,
}

impl StateManager {
    /// Create a manager rooted at `state_dir`, creating the directory
    /// (and missing parents) if it does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`io::Error`] if the directory cannot be created.
    pub fn new<P: AsRef<Path>>(state_dir: P) -> io::Result<Self> {
        let state_dir = state_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&state_dir)?;
        Ok(Self { state_dir })
    }

    /// The state directory this manager writes under.
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Path of the `wilson.json` scored-profiles file.
    pub fn wilson_path(&self) -> PathBuf {
        self.state_path("wilson.json")
    }

    /// Path of the `linucb.json` bandit-weights file.
    pub fn linucb_path(&self) -> PathBuf {
        self.state_path("linucb.json")
    }

    /// Path of the `witness.jsonl` append-only witness log.
    pub fn witness_path(&self) -> PathBuf {
        self.state_path("witness.jsonl")
    }

    /// Path of the `cowboy.jsonl` append-only memory log.
    pub fn cowboy_path(&self) -> PathBuf {
        self.state_path("cowboy.jsonl")
    }

    /// Path of the `bus.jsonl` append-only event-history log.
    pub fn bus_path(&self) -> PathBuf {
        self.state_path("bus.jsonl")
    }

    /// Generic named path under the state directory.
    ///
    /// This is the building block for the named paths above and for any
    /// caller-defined file layout.
    pub fn state_path(&self, name: &str) -> PathBuf {
        self.state_dir.join(name)
    }

    /// Return true if any of the known state files exists.
    pub fn exists(&self) -> io::Result<bool> {
        for p in [
            self.wilson_path(),
            self.linucb_path(),
            self.witness_path(),
            self.cowboy_path(),
            self.bus_path(),
        ] {
            if p.exists() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// List the plain files directly inside the state directory.
    ///
    /// Atomic-write in-flight `*.tmp` files are excluded.
    pub fn list_files(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&self.state_dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if entry.file_type()?.is_file() && !name.ends_with(".tmp") {
                names.push(name.into_owned());
            }
        }
        names.sort();
        Ok(names)
    }

    /// Save a JSON payload at `name` inside the state dir (atomically).
    ///
    /// Returns the full path written.
    ///
    /// # Errors
    ///
    /// Returns [`io::Error`] on serialization or atomic-write failure.
    pub fn save_json<T: Serialize>(&self, name: &str, payload: &T) -> io::Result<PathBuf> {
        let path = self.state_path(name);
        atomic_write_json(&path, payload)?;
        Ok(path)
    }

    /// Load a JSON payload from `name` inside the state dir.
    ///
    /// Returns `Ok(None)` if the file does not exist.
    pub fn load_json<T: DeserializeOwned>(&self, name: &str) -> io::Result<Option<T>> {
        load_json(self.state_path(name))
    }

    /// Save JSONL records at `name` inside the state dir (atomically).
    ///
    /// Returns the full path written.
    pub fn save_jsonl<T: Serialize>(&self, name: &str, records: &[T]) -> io::Result<PathBuf> {
        let path = self.state_path(name);
        atomic_write_jsonl(&path, records)?;
        Ok(path)
    }

    /// Load JSONL records from `name` inside the state dir.
    ///
    /// Returns an empty vector if the file does not exist.
    pub fn load_jsonl<T: DeserializeOwned>(&self, name: &str) -> io::Result<Vec<T>> {
        load_jsonl(self.state_path(name))
    }

    /// Append a single JSONL record to `name` inside the state dir.
    ///
    /// Returns the full path appended to. The parent directory is the
    /// state dir, which already exists; the file is created if missing.
    pub fn append_jsonl<T: Serialize>(&self, name: &str, record: &T) -> io::Result<PathBuf> {
        let path = self.state_path(name);
        append_jsonl(&path, record)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn test_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quilt-state-mgr-test-{}-{}-{}",
            tag,
            std::process::id(),
            n
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn new_creates_dir() {
        let dir = test_dir("new");
        let nested = dir.join("a").join("b");
        assert!(!nested.exists());
        StateManager::new(&nested).unwrap();
        assert!(nested.is_dir());
    }

    #[test]
    fn named_paths_point_inside_state_dir() {
        let dir = test_dir("paths");
        let sm = StateManager::new(&dir).unwrap();
        assert_eq!(sm.wilson_path(), dir.join("wilson.json"));
        assert_eq!(sm.linucb_path(), dir.join("linucb.json"));
        assert_eq!(sm.witness_path(), dir.join("witness.jsonl"));
        assert_eq!(sm.cowboy_path(), dir.join("cowboy.jsonl"));
        assert_eq!(sm.bus_path(), dir.join("bus.jsonl"));
        assert_eq!(sm.state_path("custom.bin"), dir.join("custom.bin"));
    }

    #[test]
    fn exists_false_on_empty_then_true_after_save() {
        let dir = test_dir("exists");
        let sm = StateManager::new(&dir).unwrap();
        assert!(!sm.exists().unwrap());
        sm.save_json("wilson.json", &json!({"schema": 1})).unwrap();
        assert!(sm.exists().unwrap());
    }

    #[test]
    fn exists_via_append_only_file() {
        let dir = test_dir("exists-append");
        let sm = StateManager::new(&dir).unwrap();
        assert!(!sm.exists().unwrap());
        sm.append_jsonl("witness.jsonl", &json!({"event": "boot"}))
            .unwrap();
        assert!(sm.exists().unwrap());
    }

    #[test]
    fn json_roundtrip_named() {
        let dir = test_dir("json-rt");
        let sm = StateManager::new(&dir).unwrap();
        let payload = json!({"schema": 1, "weights": [0.5, 0.25]});
        let path = sm.save_json("linucb.json", &payload).unwrap();
        assert_eq!(path, sm.linucb_path());
        let back: serde_json::Value = sm.load_json("linucb.json").unwrap().unwrap();
        assert_eq!(back, payload);
    }

    #[test]
    fn jsonl_roundtrip_and_append_named() {
        let dir = test_dir("jsonl-rt");
        let sm = StateManager::new(&dir).unwrap();
        let records = vec![json!({"e": 1}), json!({"e": 2})];
        sm.save_jsonl("bus.jsonl", &records).unwrap();
        sm.append_jsonl("bus.jsonl", &json!({"e": 3})).unwrap();
        let back: Vec<serde_json::Value> = sm.load_jsonl("bus.jsonl").unwrap();
        assert_eq!(
            back,
            vec![json!({"e": 1}), json!({"e": 2}), json!({"e": 3})]
        );
    }

    #[test]
    fn load_missing_named_returns_none_and_empty() {
        let dir = test_dir("missing");
        let sm = StateManager::new(&dir).unwrap();
        let j: Option<serde_json::Value> = sm.load_json("ghost.json").unwrap();
        assert!(j.is_none());
        let l: Vec<serde_json::Value> = sm.load_jsonl("ghost.jsonl").unwrap();
        assert!(l.is_empty());
    }

    #[test]
    fn list_files_excludes_tmp_and_sorts() {
        let dir = test_dir("list");
        let sm = StateManager::new(&dir).unwrap();
        sm.save_json("wilson.json", &json!({"schema": 1})).unwrap();
        sm.save_jsonl("witness.jsonl", &[json!({"e": 1})]).unwrap();
        sm.save_json("linucb.json", &json!({"schema": 1})).unwrap();
        // Plant a stale in-flight tmp file — it must not be listed.
        // (Written after the saves so the atomic-write rename doesn't
        // consume it.)
        std::fs::write(dir.join("cowboy.jsonl.tmp"), "partial").unwrap();
        let files = sm.list_files().unwrap();
        assert_eq!(
            files,
            vec![
                "linucb.json".to_string(),
                "wilson.json".to_string(),
                "witness.jsonl".to_string(),
            ]
        );
        // The stale tmp is still on disk but excluded from listing.
        assert!(dir.join("cowboy.jsonl.tmp").exists());
    }

    #[test]
    fn list_files_ignores_subdirs() {
        let dir = test_dir("list-dirs");
        let sm = StateManager::new(&dir).unwrap();
        std::fs::create_dir(dir.join("bridge")).unwrap();
        sm.save_json("wilson.json", &json!({})).unwrap();
        assert_eq!(sm.list_files().unwrap(), vec!["wilson.json".to_string()]);
    }

    #[test]
    fn named_writes_leave_no_tmp() {
        let dir = test_dir("no-tmp");
        let sm = StateManager::new(&dir).unwrap();
        sm.save_json("wilson.json", &json!({"schema": 1})).unwrap();
        sm.save_jsonl("witness.jsonl", &[json!({"e": 1})]).unwrap();
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "tmp leftovers: {leftovers:?}");
    }

    #[test]
    fn strongly_typed_payloads_work() {
        #[derive(Debug, serde::Serialize, serde::Deserialize, PartialEq)]
        struct Profile {
            schema: i64,
            score: f64,
        }
        let dir = test_dir("typed");
        let sm = StateManager::new(&dir).unwrap();
        let profile = Profile {
            schema: 1,
            score: 0.9,
        };
        sm.save_json("wilson.json", &profile).unwrap();
        let back: Profile = sm.load_json("wilson.json").unwrap().unwrap();
        assert_eq!(back, profile);
    }
}
