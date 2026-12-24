# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-24

### Added

- Rust port of the Python `quilt_state.state` module, generalized over any
  `serde`-serializable payload.
- `atomic_write_json` / `atomic_write_jsonl`: write-temp-then-rename atomic
  writes; readers never observe a torn payload.
- `load_json` / `load_jsonl`: absence-tolerant loads (missing file → `None` /
  empty vec); corruption → `io::ErrorKind::InvalidData`.
- `append_jsonl` for append-only JSONL logs (witness events, audit trails).
- `check_schema` + `SchemaError`: explicit schema-version gating for payload
  migrations, with `SCHEMA_VERSION` constant.
- `StateManager`: directory-rooted state management with named paths
  (`wilson.json`, `linucb.json`, `witness.jsonl`, `cowboy.jsonl`, `bus.jsonl`),
  generic `state_path(name)`, `exists()`, and `.tmp`-excluding `list_files()`.
- 24 unit/integration tests plus crate-level doctests.
- CI: stable + beta toolchains, clippy `-D warnings`, rustfmt, docs with
  `-D warnings`.

[Unreleased]: https://github.com/SuperInstance/quilt-state-rust/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/SuperInstance/quilt-state-rust/releases/tag/v0.1.0
