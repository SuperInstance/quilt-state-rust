//! Schema-version error type.

use std::fmt;

/// Error returned when a persisted payload carries a schema version
/// different from the one the caller expects.
///
/// The caller is responsible for handling this error (e.g. by running a
/// migration), mirroring the Python original where `check_schema` raises
/// `ValueError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    /// The schema version the caller expected.
    pub expected: i64,
    /// The schema version actually found in the payload.
    pub actual: Option<serde_json::Value>,
    /// What kind of payload was being checked (used in the message).
    pub kind: String,
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Schema mismatch for {}: expected {}, got {}. Run a migration.",
            self.kind,
            self.expected,
            self.actual
                .as_ref()
                .map_or("missing".to_string(), |v| v.to_string())
        )
    }
}

impl std::error::Error for SchemaError {}

impl From<SchemaError> for std::io::Error {
    fn from(err: SchemaError) -> Self {
        std::io::Error::new(std::io::ErrorKind::InvalidData, err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_includes_all_fields() {
        let err = SchemaError {
            expected: 1,
            actual: Some(serde_json::json!(2)),
            kind: "profile".to_string(),
        };
        let msg = err.to_string();
        assert!(msg.contains("profile"));
        assert!(msg.contains("expected 1"));
        assert!(msg.contains("2"));
        assert!(msg.contains("migration"));
    }

    #[test]
    fn display_handles_missing_actual() {
        let err = SchemaError {
            expected: 1,
            actual: None,
            kind: "state".to_string(),
        };
        assert!(err.to_string().contains("missing"));
    }

    #[test]
    fn is_std_error() {
        let err: Box<dyn std::error::Error> = Box::new(SchemaError {
            expected: 1,
            actual: None,
            kind: "x".to_string(),
        });
        assert!(!err.to_string().is_empty());
    }
}
