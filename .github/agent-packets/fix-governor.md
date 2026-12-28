# Audit-fix packet fix-governor batch A
Base branch: sr-gha-governor-a-24 (existing PR branch = fix in place; main = missing packet, smaller split).
Muse exact-head audit defects to fix: Declare rate-limit module, attach tower-governor to router, compiled 429 test green, feature default-off proof. Strip churn.
Rules: owned files only; NEVER edit .github/workflows/**; NEVER repo-wide cargo fmt (format owned files only, revert churn in unowned files); feature default-OFF; Casbin on money/merchant surfaces; no mock/fake success, no invented hashes, testnet only; red test first where feasible; report.md verdict FIXED/BLOCKED/UNKNOWN exact red/green counts, utilization, glue/deleted/net lines. Fail twice = park BLOCKED with evidence, no hand-roll fallback. No secrets printed/committed.
