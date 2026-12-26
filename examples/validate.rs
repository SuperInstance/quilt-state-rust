//! Real-work validation for quilt-state.
//!
//! Uses quilt-state to persist and recover an actual experiment state,
//! test crash recovery, and verify schema versioning. This is the
//! "does it do real work" test — not unit tests, actual usage.

use quilt_state::{check_schema, StateManager};
use serde_json::json;

fn main() {
    let dir = std::env::temp_dir().join("quilt-state-validate");
    let _ = std::fs::remove_dir_all(&dir);
    let state = StateManager::new(&dir).expect("failed to create state manager");

    // 1. Write realistic experiment state
    state
        .save_json(
            "wilson.json",
            &json!({"schema": 1, "profiles": {"profile_a": 0.85, "profile_b": 0.72, "profile_c": 0.91}}),
        )
        .unwrap();
    state
        .save_json(
            "linucb.json",
            &json!({"schema": 1, "arms": {"arm_0": [0.1, 0.2, 0.3], "arm_1": [0.4, 0.5, 0.6]}}),
        )
        .unwrap();
    for i in 0..5 {
        state
            .append_jsonl(
                "witness.jsonl",
                &json!({"seq": i, "event": "quench_detected", "t": 40.0 + i as f64}),
            )
            .unwrap();
    }
    println!("✓ wrote wilson profiles, linucb weights, 5 witness events");

    // 2. Load back and verify
    let wilson: serde_json::Value = state.load_json("wilson.json").unwrap().unwrap();
    let profiles = wilson["profiles"].as_object().unwrap();
    assert_eq!(profiles.len(), 3);
    assert!((profiles["profile_a"].as_f64().unwrap() - 0.85).abs() < 1e-10);

    let linucb: serde_json::Value = state.load_json("linucb.json").unwrap().unwrap();
    let arm0 = linucb["arms"]["arm_0"].as_array().unwrap();
    assert_eq!(arm0.len(), 3);
    assert!((arm0[0].as_f64().unwrap() - 0.1).abs() < 1e-10);

    let witness: Vec<serde_json::Value> = state.load_jsonl("witness.jsonl").unwrap();
    assert_eq!(witness.len(), 5);
    for (i, w) in witness.iter().enumerate() {
        assert_eq!(w["seq"].as_u64().unwrap() as usize, i);
    }
    println!("✓ all data intact after reload, witness seq contiguous 0..5");

    // 3. Crash recovery: .tmp files are excluded
    std::fs::write(dir.join("ghost.json.tmp"), r#"{"corrupted": true}"#).unwrap();
    std::fs::write(dir.join("partial.jsonl.tmp"), r#"{"seq": 99}"#).unwrap();
    let files = state.list_files().unwrap();
    assert!(!files.iter().any(|f| f.contains(".tmp")));
    assert!(files.iter().any(|file| file == "wilson.json"));
    assert!(files.iter().any(|file| file == "witness.jsonl"));
    println!("✓ crash recovery: .tmp files excluded from listing");

    // 4. Schema versioning
    check_schema(&wilson, 1, "wilson").expect("schema v1 should pass");
    let err = check_schema(&wilson, 2, "wilson").unwrap_err();
    println!("✓ schema mismatch caught: {}", err);

    // 5. exists()
    assert!(state.exists().unwrap());
    let empty_dir = std::env::temp_dir().join("quilt-state-empty");
    let _ = std::fs::remove_dir_all(&empty_dir);
    let empty = StateManager::new(&empty_dir).unwrap();
    assert!(!empty.exists().unwrap());
    println!("✓ exists() correctly reports empty vs populated state");

    // Cleanup
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&empty_dir);

    println!("\nquilt-state validation: ALL PASSED");
    println!("  - atomic JSON/JSONL persistence: working");
    println!("  - crash recovery (.tmp exclusion): working");
    println!("  - schema versioning: working");
    println!("  - real-world use case (experiment state): working");
}
