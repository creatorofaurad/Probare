# Public Vulnerability Disclosure Registry

This registry tracks **public metadata only** for coordinated vulnerability disclosures produced using `probare`. Full technical advisories, reproducer harnesses, and vendor patches under coordinated disclosure embargoes are strictly excluded from public release branches until their respective disclosure dates.

| Component / Project | Status | Reference / Severity | Embargo / Public Date |
| :--- | :--- | :--- | :--- |
| **DPDK** (3 validated vulnerabilities) | Validated by vendor; under coordinated disclosure embargo | CVSS 7.5 (High), CVSS 6.5 (Medium), CVSS 4.5 (Medium) | **Embargo lifts 2027-01-11** — no technical details, file locations, patches, or PoCs published prior to embargo expiration |
| **AOSP Trusty TEE** (VirtIO modular-cancellation report) | Confirmed valid (marked internal duplicate) | Google Issue `575234286` (duplicate of `508734168`) | Public status metadata only |
| **Zephyr RTOS VirtIO** (public regression/verification harness) | Public upstream CVE / issue verification slices | `CVE-2026-13212` (fixed in `v4.4.2`), upstream issues `#122029` / `#122559` | Public (`targets/virtio/`) |

## Disclosure Policy

- Embargoed technical reports, source locations, patches, and proof-of-concept inputs are never committed to public release branches prior to vendor-agreed disclosure dates.
- After an embargo lifts, corresponding self-contained C verification slices and signed `.pch v2` proof bundles may be published alongside upstream fix commits.
