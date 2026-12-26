//! Generic atomic file I/O for JSON and JSONL payloads.
//!
//! Every whole-file write goes to its own sibling `.tmp` file, is flushed to
//! disk, and is then renamed over the target with [`std::fs::rename`], so a
//! reader sees either the previous complete contents or some writer's new
//! complete contents. With several writers the last rename wins.
//!
//! JSON has no NaN or infinity: `serde_json` writes them as `null`, which does
//! not load back into an `f64` field.
//!
//! Loading is deliberately forgiving about *absence* (missing files yield
//! `Ok(None)` / `Ok(vec![])`) and strict about *corruption* (invalid JSON
//! surfaces as [`std::io::Error`] with [`std::io::ErrorKind::InvalidData`]).

use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::SchemaError;

/// The schema version this crate was written against.
pub const SCHEMA_VERSION: i64 = 1;

/// Serialize `records` as JSONL and write them atomically to `path`.
///
/// The parent directory is created if it does not exist. The write goes to a
/// temporary file of its own, which is then renamed over `path`, so readers
/// never see a partial file.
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
    let mut out = String::new();
    for r in records {
        let line = serde_json::to_string(r).map_err(to_invalid_data)?;
        out.push_str(&line);
        out.push('\n');
    }
    replace_file(path.as_ref(), out.as_bytes())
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
    let Some(text) = read_if_present(path.as_ref())? else {
        return Ok(Vec::new());
    };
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
    let mut f = OpenOptions::new().create(true).append(true).open(p)?;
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
    let text = serde_json::to_string_pretty(payload).map_err(to_invalid_data)?;
    replace_file(path.as_ref(), text.as_bytes())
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
    let Some(text) = read_if_present(path.as_ref())? else {
        return Ok(None);
    };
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

/// A temporary path next to `p` that no other write uses: process id plus a
/// counter. The name is kept short so that a long target name still works.
fn tmp_path(p: &Path) -> std::path::PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stem: String = p
        .file_name()
        .map_or("state".into(), |s| s.to_string_lossy())
        .chars()
        .take(40)
        .collect();
    p.with_file_name(format!("{stem}.{}.{n}.tmp", std::process::id()))
}

/// Write `bytes` to a fresh temporary file, flush it to disk, then rename it
/// over `p`. The temporary file is removed if any step fails.
fn replace_file(p: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(parent)?;
    let (tmp, mut file) = loop {
        let tmp = tmp_path(p);
        // `create_new` refuses a file left behind by an earlier process.
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    };
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let renamed = written.and_then(|()| std::fs::rename(&tmp, p));
    if renamed.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    renamed?;
    // Make the rename itself durable.
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}

/// Read `p` as text; `Ok(None)` only if there is no such file.
fn read_if_present(p: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(p) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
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
    fn many_writers_and_a_reader_never_see_a_torn_file() {
        use std::sync::atomic::AtomicBool;
        let dir = test_dir("threads");
        let path = dir.join("shared.json");
        let body = |w: usize| json!({"w": w, "pad": "x".repeat(2000 + w * 500)});
        atomic_write_json(&path, &body(0)).unwrap();
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            let reader = s.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    let v: serde_json::Value = load_json(&path).unwrap().unwrap();
                    let w = v["w"].as_u64().unwrap() as usize;
                    assert_eq!(v, body(w));
                }
            });
            let writers: Vec<_> = (0..4)
                .map(|w| {
                    let (path, body) = (&path, &body);
                    s.spawn(move || {
                        for _ in 0..50 {
                            atomic_write_json(path, &body(w)).unwrap();
                            atomic_write_jsonl(path.with_extension("jsonl"), &[body(w)]).unwrap();
                        }
                    })
                })
                .collect();
            let results: Vec<_> = writers.into_iter().map(|h| h.join()).collect();
            stop.store(true, Ordering::Relaxed);
            assert!(results.iter().all(Result::is_ok));
            reader.join().unwrap();
        });
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    }

    #[test]
    fn unreadable_path_is_an_error_not_missing() {
        // A regular file used as a directory: the answer is not "no such state".
        let dir = test_dir("notdir");
        std::fs::write(dir.join("f"), "x").unwrap();
        let p = dir.join("f").join("state.json");
        assert!(load_json::<_, serde_json::Value>(&p).is_err());
        assert!(load_jsonl::<_, serde_json::Value>(&p).is_err());
    }

    #[test]
    fn long_file_name_can_be_written() {
        let dir = test_dir("long");
        let path = dir.join("n".repeat(253));
        atomic_write_json(&path, &json!({})).unwrap();
        assert!(path.exists());
    }
}
