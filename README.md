# quilt-state

Atomic file I/O, JSONL persistence, and schema-versioned state management — a
small, self-contained Rust library with strong opinions about *how* state
reaches disk and none about *what* you store.

[![CI](https://github.com/SuperInstance/quilt-state-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/SuperInstance/quilt-state-rust/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/quilt-state.svg)](https://crates.io/crates/quilt-state)
[![docs.rs](https://img.shields.io/docsrs/quilt-state)](https://docs.rs/quilt-state)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

## Guarantees

- **Atomic visibility.** Every whole-file write goes to its own sibling
  `.tmp` file, is flushed to disk, and is then renamed over the destination.
  A concurrent reader sees either the old contents or one writer's complete
  new contents. With several writers the last rename wins; there is no
  locking, so a read-modify-write can still lose an update. A process that
  dies mid-write can leave a `.tmp` file behind.
- **Appends are plain appends.** `append_jsonl` is not crash-atomic.
- **JSON limits.** NaN and infinity are written as `null` and do not load
  back into an `f64`.
- **Absence is not an error.** Loading a missing file returns `None` (JSON)
  or an empty vec (JSONL). Corruption, by contrast, surfaces loudly as
  `io::ErrorKind::InvalidData`.
- **Explicit versioning.** `check_schema` turns silent schema drift into a
  loud `SchemaError` the caller must handle (e.g. by running a migration).

## Quick start

Add to `Cargo.toml`:

```toml
[dependencies]
quilt-state = "0.1"
serde_json = "1"
```

```rust,no_run
use quilt_state::{StateManager, SCHEMA_VERSION, check_schema};
use serde_json::json;

fn main() -> std::io::Result<()> {
    let sm = StateManager::new("state")?; // dir is created if missing

    // Load-tolerant, save-atomic.
    let prev: Option<serde_json::Value> = sm.load_json("wilson.json")?;

    sm.save_json("wilson.json", &json!({"schema": SCHEMA_VERSION, "score": 0.9}))?;

    // Gate evolution explicitly.
    let payload: serde_json::Value = sm.load_json("wilson.json")?.unwrap();
    check_schema(&payload, SCHEMA_VERSION, "wilson")?;

    // Append-only JSONL logs (witness events, audit trails).
    sm.append_jsonl("witness.jsonl", &json!({"event": "boot"}))?;

    // Directory hygiene.
    assert!(sm.exists()?);                    // any known state file present?
    assert!(!sm.list_files()?.iter().any(|f| f.ends_with(".tmp")));
    Ok(())
}
```

## API

### Free functions (`quilt_state::*`)

| Function | Purpose |
|---|---|
| `atomic_write_json(path, &payload)` | Pretty JSON, atomic |
| `atomic_write_jsonl(path, &[records])` | JSONL, atomic |
| `append_jsonl(path, &record)` | Append one JSONL line (not crash-atomic) |
| `load_json::<_, T>(path)` → `io::Result<Option<T>>` | Missing → `None` |
| `load_jsonl::<_, T>(path)` → `io::Result<Vec<T>>` | Missing → `[]`, blanks skipped |
| `file_exists(path)` → `bool` | |
| `check_schema(&value, expected, kind)` → `Result<(), SchemaError>` | Version gate |
| `SCHEMA_VERSION` | The version this crate targets |

All I/O is generic over [`serde`](https://docs.rs/serde): any `Serialize` /
`DeserializeOwned` payload works, including strongly-typed structs.

### `StateManager`

A thin, schema-agnostic wrapper over a state directory with named paths for
the original Quilt components (`wilson.json`, `linucb.json`, `witness.jsonl`,
`cowboy.jsonl`, `bus.jsonl`), plus:

- `StateManager::new(dir)` — creates the directory tree if missing.
- `state_path(name)` — generic named-path building block.
- `exists()` — true if any known state file exists.
- `list_files()` — plain files in the dir, excluding in-flight `.tmp`.
- `save_json` / `load_json` / `save_jsonl` / `load_jsonl` / `append_jsonl` —
  named variants of the free functions, returning the path written.

## Provenance

This crate is a Rust port of the Python `quilt_state.state` module (atomic
file IO + schema versioning + `StateManager`) from the Quilt project,
generalized over any serde payload. The Python original is ~120 lines; this
port keeps the same surface and adds compile-time serialization safety.

## Version history

| Version | Released | What changed |
|---|---|---|
| 0.1.1 | see crates.io | Concurrent writers no longer share a temporary file; writes are flushed to disk; an unreadable file is an error, not "missing". |
| 0.1.0 | see crates.io | First release. |

## License

MIT, © 2026 Casey Digennaro. See [LICENSE](LICENSE).
