//! Generic atomic file I/O for JSON and JSONL payloads.
//!
//! Every write goes through a sibling `.tmp` file followed by an atomic
//! [`std::fs::rename`], so a reader never observes a torn payload: it sees
//! either the previous complete contents or the new complete contents.
//!
//! Loading is deliberately forgiving about *absence* (missing files yield
//! `Ok(None)` / `Ok(vec![])`) and strict about *corruption* (invalid JSON
//! surfaces as [`std::io::Error`] with [`std::io::ErrorKind::InvalidData`]).

use std::io::{self, ErrorKind};
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::SchemaError;

/// The schema version this crate was written against.
pub const SCHEMA_VERSION: i64 = 1;

/// Serialize `records` as JSONL and write them atomically to `path`.
///
/// The parent directory is created if it does not exist. The write is
/// performed to `path` with a `.tmp` suffix appended, then renamed over
/// `path`, so readers never see a partial file.
///
/// # Errors
///
/// Returns [`io::Error`] if the directory cannot be created, the temporary
/// file cannot be written, or the rename fails.
pub fn atomic_write_jsonl<P, T>(path: P, records: &[T]) -> io::Result<()>
where
    P: AsRef<Path>,
    T: Serialize,
{
    let p = path.as_ref();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = tmp_path(p);
    let mut out = String::new();
    for r in records {
        let line = serde_json::to_string(r).map_err(to_invalid_data)?;
        out.push_str(&line);
        out.push('\n');
    }
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, p)?;
    Ok(())
}

/// Load JSONL records from `path`, skipping blank lines.
///
/// Returns an empty vector if the file does not exist.
///
/// # Errors
///
/// Returns [`io::Error`] with [`ErrorKind::InvalidData`] if a non-blank
/// line is not valid JSON for `T`.
pub fn load_jsonl<P, T>(path: P) -> io::Result<Vec<T>>
where
    P: AsRef<Path>,
    T: DeserializeOwned,
{
    let p = path.as_ref();
    if !p.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(p)?;
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(to_invalid_data))
        .collect()
}

/// Append a single record as one JSONL line to `path`.
///
/// The parent directory is created if it does not exist. Unlike the
/// atomic writers this is a plain append and is not crash-atomic; pair it
/// with a load-and-rewrite via [`atomic_write_jsonl`] when that matters.
///
/// # Errors
///
/// Returns [`io::Error`] if the directory cannot be created, the record
/// cannot be serialized, or the append fails.
pub fn append_jsonl<P, T>(path: P, record: &T) -> io::Result<()>
where
    P: AsRef<Path>,
    T: Serialize,
{
    let p = path.as_ref();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut line = serde_json::to_string(record).map_err(to_invalid_data)?;
    line.push('\n');
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)?;
    f.write_all(line.as_bytes())?;
    Ok(())
}

/// Serialize `payload` as pretty-printed JSON and write it atomically to `path`.
///
/// Same write-temp-then-rename discipline as [`atomic_write_jsonl`].
///
/// # Errors
///
/// Returns [`io::Error`] if the directory cannot be created, the temporary
/// file cannot be written, or the rename fails.
pub fn atomic_write_json<P, T>(path: P, payload: &T) -> io::Result<()>
where
    P: AsRef<Path>,
    T: Serialize,
{
    let p = path.as_ref();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = tmp_path(p);
    let text = serde_json::to_string_pretty(payload).map_err(to_invalid_data)?;
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, p)?;
    Ok(())
}

/// Load a single JSON object from `path`.
///
/// Returns `Ok(None)` if the file does not exist.
///
/// # Errors
///
/// Returns [`io::Error`] with [`ErrorKind::InvalidData`] if the file is
/// not valid JSON for `T`.
pub fn load_json<P, T>(path: P) -> io::Result<Option<T>>
where
    P: AsRef<Path>,
    T: DeserializeOwned,
{
    let p = path.as_ref();
    if !p.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(p)?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(to_invalid_data)
}

/// Return true if `path` exists.
pub fn file_exists<P: AsRef<Path>>(path: P) -> bool {
    path.as_ref().exists()
}

/// Check that `value` carries the expected `schema` field.
///
/// Returns `Ok(())` when `value["schema"] == expected`. Otherwise returns
/// a [`SchemaError`] describing the mismatch; the caller is responsible
/// for handling it (e.g. by running a migration).
///
/// # Examples
///
/// ```
/// use quilt_state::{check_schema, SCHEMA_VERSION};
///
/// let payload = serde_json::json!({"schema": SCHEMA_VERSION, "data": 42});
/// assert!(check_schema(&payload, SCHEMA_VERSION, "profile").is_ok());
///
/// let stale = serde_json::json!({"schema": 0});
/// let err = check_schema(&stale, SCHEMA_VERSION, "profile").unwrap_err();
/// assert_eq!(err.expected, 1);
/// assert_eq!(err.actual, Some(serde_json::json!(0)));
/// ```
pub fn check_schema(
    value: &serde_json::Value,
    expected: i64,
    kind: &str,
) -> Result<(), SchemaError> {
    let actual = value.get("schema").cloned();
    match actual.as_ref().and_then(serde_json::Value::as_i64) {
        Some(v) if v == expected => Ok(()),
        _ => Err(SchemaError {
            expected,
            actual,
            kind: kind.to_string(),
        }),
    }
}

/// Compute the temporary path used during atomic writes.
fn tmp_path(p: &Path) -> std::path::PathBuf {
    let mut name = p.file_name().map_or_else(
        || std::ffi::OsString::from("state"),
        std::ffi::OsString::from,
    );
    name.push(".tmp");
    p.with_file_name(name)
}

/// Map a `serde_json` error into [`io::Error`] with [`ErrorKind::InvalidData`].
fn to_invalid_data(err: serde_json::Error) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Fresh, unique temp dir per test: `target/test-tmp/<test>-<pid>-<counter>`.
    fn test_dir(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quilt-state-test-{}-{}-{}",
            tag,
            std::process::id(),
            n
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn json_roundtrip() {
        let dir = test_dir("json-rt");
        let path = dir.join("obj.json");
        let payload = json!({"schema": 1, "name": "wilson"});
        atomic_write_json(&path, &payload).unwrap();
        let back: serde_json::Value = load_json(&path).unwrap().unwrap();
        assert_eq!(back, payload);
    }

    #[test]
    fn jsonl_roundtrip_skips_blanks() {
        let dir = test_dir("jsonl-rt");
        let path = dir.join("log.jsonl");
        let records = vec![json!({"a": 1}), json!({"b": 2})];
        atomic_write_jsonl(&path, &records).unwrap();
        // Insert a blank line to prove the loader skips it.
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n\n");
        std::fs::write(&path, &text).unwrap();
        let back: Vec<serde_json::Value> = load_jsonl(&path).unwrap();
        assert_eq!(back, records);
    }

    #[test]
    fn load_json_missing_returns_none() {
        let dir = test_dir("json-missing");
        let back: Option<serde_json::Value> = load_json(dir.join("nope.json")).unwrap();
        assert!(back.is_none());
    }

    #[test]
    fn load_jsonl_missing_returns_empty() {
        let dir = test_dir("jsonl-missing");
        let back: Vec<serde_json::Value> = load_jsonl(dir.join("nope.jsonl")).unwrap();
        assert!(back.is_empty());
    }

    #[test]
    fn append_jsonl_appends_and_creates_parent() {
        let dir = test_dir("append");
        let path = dir.join("sub").join("log.jsonl");
        append_jsonl(&path, &json!({"n": 1})).unwrap();
        append_jsonl(&path, &json!({"n": 2})).unwrap();
        let back: Vec<serde_json::Value> = load_jsonl(&path).unwrap();
        assert_eq!(back, vec![json!({"n": 1}), json!({"n": 2})]);
    }

    #[test]
    fn atomic_write_leaves_no_tmp_file() {
        let dir = test_dir("no-tmp");
        let path = dir.join("obj.json");
        atomic_write_json(&path, &json!({"x": 1})).unwrap();
        atomic_write_jsonl(path.with_extension("jsonl"), &[json!({"x": 1})]).unwrap();
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "tmp leftovers: {leftovers:?}");
    }

    #[test]
    fn atomic_write_creates_missing_parent_dirs() {
        let dir = test_dir("mk-parent");
        let path = dir.join("deep").join("deeper").join("obj.json");
        atomic_write_json(&path, &json!({"x": 1})).unwrap();
        assert!(path.exists());
    }

    #[test]
    fn file_exists_reports_presence() {
        let dir = test_dir("exists");
        let path = dir.join("f.json");
        assert!(!file_exists(&path));
        atomic_write_json(&path, &json!({})).unwrap();
        assert!(file_exists(&path));
    }

    #[test]
    fn load_json_corrupt_is_invalid_data() {
        let dir = test_dir("corrupt");
        let path = dir.join("bad.json");
        std::fs::write(&path, "{not json").unwrap();
        let err = load_json::<_, serde_json::Value>(&path).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn check_schema_ok_and_err() {
        let good = json!({"schema": SCHEMA_VERSION});
        assert!(check_schema(&good, SCHEMA_VERSION, "state").is_ok());

        let wrong = json!({"schema": 0});
        let err = check_schema(&wrong, SCHEMA_VERSION, "state").unwrap_err();
        assert_eq!(err.expected, SCHEMA_VERSION);
        assert_eq!(err.actual, Some(json!(0)));
        assert_eq!(err.kind, "state");

        let absent = json!({"data": 1});
        assert!(check_schema(&absent, SCHEMA_VERSION, "state").is_err());
    }

    #[test]
    fn tmp_path_appends_suffix() {
        let p = std::path::Path::new("/some/dir/file.json");
        assert_eq!(tmp_path(p), std::path::Path::new("/some/dir/file.json.tmp"));
    }
}
