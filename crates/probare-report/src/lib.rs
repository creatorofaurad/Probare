//! Machine-readable output: JSON and SARIF (spec section 6).
//!
//! The JSON schema is a public, versioned contract. Changing a field's
//! meaning requires a new schema version, never an in-place edit.

/// Version of the JSON report schema.
pub const REPORT_SCHEMA_VERSION: &str = "1";
