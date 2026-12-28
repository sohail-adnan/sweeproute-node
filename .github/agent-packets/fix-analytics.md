# Audit-fix packet fix-analytics batch D
Base branch: sr-gha-analytics-27 (existing PR branch = fix in place; main = missing packet, smaller split).
Muse exact-head audit defects to fix: Fix cargo-deny licenses, mock FX not default-on, real aggregates or BLOCKED, strip churn, default-off.
Rules: owned files only; NEVER edit .github/workflows/**; NEVER repo-wide cargo fmt (format owned files only, revert churn in unowned files); feature default-OFF; Casbin on money/merchant surfaces; no mock/fake success, no invented hashes, testnet only; red test first where feasible; report.md verdict FIXED/BLOCKED/UNKNOWN exact red/green counts, utilization, glue/deleted/net lines. Fail twice = park BLOCKED with evidence, no hand-roll fallback. No secrets printed/committed.
