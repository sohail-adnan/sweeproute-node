# Governor A (split, new evidence: no-edit twice on full packet)
ONLY files: Cargo.toml, src/ratelimit.rs (new), report.md. Do NOT edit src/api.rs or src/main.rs.
Step1 stub test first in src/ratelimit.rs: test limit 60/60s config + 429 shape constants. Red count.
Step2 add tower-governor exact pin default-features=false minimal, GovernorLayer builder fn + policy struct only. Green focused test.
Report utilization/glue/deleted/net. Rust 1.101. Library first, no hand limiter. MUST EDIT listed files, never ask questions.
