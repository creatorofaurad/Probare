# ADR 0002: Everything external is versioned
- Status: accepted
- Decision: spec versions are immutable; JSON reports and (later) certificates
  carry a schema version; error and outcome codes are stable strings.
- Consequences: old artifacts stay readable for years; new features need a new
  version instead of an in-place edit.
