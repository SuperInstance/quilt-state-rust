//! Atomic file I/O, JSONL persistence, and schema-versioned state management.
//!
//! `quilt-state` is a small, self-contained persistence library: it has no
//! opinions about what you store, only about *how* it reaches disk. Writes
//! are atomic (write-temp-then-rename), loads tolerate missing files, and
//! schema evolution is gated through an explicit version check.
//!
//! It is a Rust port of the Python `quilt_state.state` module, generalized
//! over any [`serde`]-serializable payload.
//!
//! # At a glance
//!
//! ```
//! use quilt_state::{StateManager, SCHEMA_VERSION, check_schema};
//! use serde_json::json;
//!
//! # fn main() -> std::io::Result<()> {
//! let dir = std::env::temp_dir().join(format!("quilt-state-doc-{}", std::process::id()));
//! let sm = StateManager::new(&dir)?;
//!
//! // Load-tolerant, save-atomic.
//! let wilson: Option<serde_json::Value> = sm.load_json("wilson.json")?;
//! # assert!(wilson.is_none());
//! sm.save_json("wilson.json", &json!({"schema": SCHEMA_VERSION, "score": 0.9}))?;
//!
//! // Gate evolution with a schema check.
//! let payload: serde_json::Value = sm.load_json("wilson.json")?.unwrap();
//! check_schema(&payload, SCHEMA_VERSION, "wilson")?;
//!
//! // Append-only JSONL logs.
//! sm.append_jsonl("witness.jsonl", &json!({"event": "boot"}))?;
//!
//! # std::fs::remove_dir_all(&dir)?;
//! # Ok(())
//! # }
//! ```
//!
//! # Guarantees
//!
//! - **Atomic visibility.** [`atomic_write_json`] and [`atomic_write_jsonl`]
//!   write a complete sibling `.tmp` file and [`std::fs::rename`] it over the
//!   destination, so a concurrent reader never observes a torn payload.
//! - **Absence is not an error.** `load_json` returns `Ok(None)` and
//!   `load_jsonl` returns `Ok(vec![])` for missing files; corruption, by
//!   contrast, surfaces as [`std::io::ErrorKind::InvalidData`].
//! - **Explicit versioning.** [`check_schema`] turns silent schema drift
//!   into a loud [`SchemaError`] the caller must handle.

mod error;
mod io;
mod manager;

pub use error::SchemaError;
pub use io::{
    append_jsonl, atomic_write_json, atomic_write_jsonl, check_schema, file_exists, load_json,
    load_jsonl, SCHEMA_VERSION,
};
pub use manager::StateManager;
