//! Blood-principle declaration gate (principle only; Rust, no new
//! language): every module declares the side effects it needs and the
//! failures it can return, and direct side-effect access in production
//! source is allowed only in adapter files declared in the registry.
//! A new file that touches fs/env/clock/network/db/chain/webhook
//! without a declaration fails this test, so the effect cannot hide.
//!
//! Limits, stated plainly: this is a lexical scan, not a proof. It
//! scans `src/`, `crates/` and a root `build.rs` whole (inline test code included,
//! so a file may over-declare an effect only its tests use; that is
//! safe, under-declaring is the hole) and skips `tests/` and
//! `tests.rs` files. Indirect effects through a declared adapter are
//! the adapter's declaration.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sweeproute_modules::{
    declared_adapters, validate_manifests, ChainReader, Clock, Effect, FailureKind, FakeChain,
    FakeClock, Module, ModuleSet, RecordingWebhook, WebhookSink,
};

#[test]
fn every_module_declares_needs_failures_and_adapters() {
    validate_manifests().expect("manifests must be complete and consistent");
    for module in Module::ALL {
        let manifest = module.manifest();
        assert_eq!(manifest.module, module);
        assert!(!manifest.needs.is_empty(), "{} needs", module.name());
        assert!(!manifest.failures.is_empty(), "{} failures", module.name());
        assert!(!manifest.adapters.is_empty(), "{} adapters", module.name());
        // Every declared need has its matching declared failure.
        for need in manifest.needs {
            assert!(
                manifest.failures.contains(&need.failure()),
                "{} needs {} but does not declare {}",
                module.name(),
                need.name(),
                need.failure().name()
            );
        }
    }
    // The money-path workers must declare what they really touch.
    for module in [Module::Watcher, Module::Sweeper] {
        for need in [Effect::Db, Effect::Chain, Effect::Clock, Effect::Network] {
            assert!(module.needs().contains(&need), "{} {need:?}", module.name());
        }
    }
    assert!(Module::Webhook.needs().contains(&Effect::Webhook));
    assert!(Module::Backup.needs().contains(&Effect::Fs));
}

#[test]
fn disabled_module_needs_no_effects_and_has_no_routes_or_worker() {
    for module in Module::ALL {
        let set = ModuleSet::resolve(module.name(), "").expect("disable one module");
        assert!(!set.is_enabled(module));
        assert!(
            !set.required_effects().is_empty() || ModuleSet::minimal() == set,
            "other modules still declare their effects"
        );
        for route in module.routes() {
            assert!(!set.route_paths().contains(route), "{route}");
        }
        if let Some(worker) = module.worker() {
            assert!(!set.worker_names().contains(&worker), "{worker}");
        }
    }
    // Minimal set needs nothing: no routes, no workers, no effects.
    assert_eq!(ModuleSet::minimal().required_effects().len(), 0);
    // Runtime can disable, never enable an absent module.
    assert!(ModuleSet::resolve("", "no-such-module").is_err());
    for module in Module::ALL {
        assert_eq!(
            ModuleSet::resolve("", module.name()).is_ok(),
            module.compiled_in(),
            "{}",
            module.name()
        );
    }
}

#[test]
fn test_doubles_are_deterministic() {
    let mut clock = FakeClock::new(1_700_000_000);
    assert_eq!(clock.now_unix(), 1_700_000_000);
    clock.advance(60);
    assert_eq!(clock.now_unix(), 1_700_000_060);

    let mut webhook = RecordingWebhook::default();
    webhook
        .deliver("payment.complete", b"{}")
        .expect("recording webhook accepts");
    assert_eq!(webhook.deliveries.len(), 1);
    assert_eq!(webhook.deliveries[0].0, "payment.complete");
    let mut failing = RecordingWebhook::failing();
    assert_eq!(
        failing.deliver("payment.complete", b"{}"),
        Err(FailureKind::WebhookDeliveryFailed)
    );

    let chain = FakeChain::new(42, 1_000);
    assert_eq!(chain.block_number(84532), Ok(42));
    assert_eq!(chain.balance_wei(84532, "0xabc"), Ok(1_000));
    assert_eq!(chain.block_number(999), Err(FailureKind::ChainUnavailable));
}

/// Direct-access patterns per effect. Kept in this test file, which is
/// excluded from its own scan.
fn patterns(effect: Effect) -> &'static [&'static str] {
    match effect {
        // `include!`/`include_str!`/`include_bytes!` read a file at
        // compile time, so they are fs access like any other read.
        Effect::Fs => &[
            "std::fs",
            "fs::",
            "File::",
            "include!(",
            "include![",
            "include!{",
            "include_str!(",
            "include_str![",
            "include_str!{",
            "include_bytes!(",
            "include_bytes![",
            "include_bytes!{",
        ],
        // `env::` covers every env entry point (`var`, `args`,
        // `temp_dir`, `current_dir`, ...), not only `var`; the
        // identifier-boundary check in `effect_detected` keeps a
        // name like `my_env::` from matching.
        Effect::Env => &[
            "std::env",
            "env::",
            "env!(",
            "env![",
            "env!{",
            "option_env!(",
            "option_env![",
            "option_env!{",
        ],
        Effect::Clock => &[
            "SystemTime::now",
            "Instant::now",
            "now_utc",
            "Utc::now",
            "Local::now",
            "chrono::",
            "OffsetDateTime::now",
            // `UNIX_EPOCH.elapsed()` reads the clock without ever
            // spelling `SystemTime::now`.
            "UNIX_EPOCH",
            "tokio::time::sleep",
            "tokio::time::interval",
        ],
        Effect::Network => &[
            "reqwest",
            "TcpListener",
            "TcpStream",
            "UdpSocket",
            "std::net",
            "tokio::net",
        ],
        Effect::Db => &["sqlx", "PgPool"],
        Effect::Chain => &["eth_", "jsonrpc"],
        Effect::Webhook => &["webhook_deliveries", "sign_webhook"],
        // `process::` covers `id`/`exit`/`abort` reached through a
        // plain `use std::process;`, with the same boundary check
        // as `env::`.
        Effect::Process => &["std::process", "process::", "Command::"],
    }
}

/// Compact form for matching: comments become a space and
/// whitespace next to `::`, `!` or `(` is removed, so spaced
/// spellings (`std :: env :: var`, `Utc :: now`, `env ! (` and a
/// comment between path segments) match the same patterns as
/// compact code. Other whitespace stays, so words cannot join into
/// a false pattern (`let h_pos` must not read as `eth_`). The raw
/// text is checked too, so normalization can only add detections,
/// never remove one the raw scan would have caught.
fn compact(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut stripped = String::with_capacity(source.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            stripped.push(' ');
        } else if bytes[i..].starts_with(b"/*") {
            let mut depth = 1usize;
            i += 2;
            while i < bytes.len() && depth > 0 {
                if bytes[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if bytes[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            stripped.push(' ');
        } else {
            let ch = source[i..].chars().next().expect("char boundary");
            stripped.push(ch);
            i += ch.len_utf8();
        }
    }
    let chars: Vec<char> = stripped.chars().collect();
    let mut out = String::with_capacity(stripped.len());
    for (idx, ch) in chars.iter().enumerate() {
        if ch.is_whitespace() {
            let prev = out.chars().last();
            let next = chars[idx..].iter().find(|c| !c.is_whitespace());
            let drop = matches!(prev, Some(':' | '!' | '(' | '[' | '{'))
                || matches!(next, Some(':' | '!' | '(' | '[' | '{'));
            if !drop {
                out.push(' ');
            }
        } else {
            out.push(*ch);
        }
    }
    out
}

fn effect_detected(effect: Effect, source: &str) -> Option<&'static str> {
    let compacted = compact(source);
    patterns(effect).iter().copied().find(|pattern| {
        // Macro patterns and the bare `env::`/`process::` module
        // patterns need an identifier boundary, so a macro named
        // `some_env!` is not read as the env macro and a module
        // named `my_env::` is not read as the env module. A path
        // separator before the pattern (`std::env::var`) still
        // counts, since `:` is not an identifier character.
        let needs_boundary = pattern.ends_with("!(")
            || pattern.ends_with("![")
            || pattern.ends_with("!{")
            || *pattern == "env::"
            || *pattern == "process::";
        let boundary = |text: &str| {
            text.match_indices(pattern).any(|(idx, _)| {
                !needs_boundary
                    || idx == 0
                    || !text[..idx]
                        .chars()
                        .last()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
        };
        boundary(source) || boundary(&compacted)
    })
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs")
            && path.file_name().is_some_and(|n| n != "tests.rs")
        {
            out.push(path);
        }
    }
}

#[test]
fn scanner_catches_macro_chrono_and_spaced_paths() {
    // Regression samples: each spelling below is the same direct
    // effect as its compact form and must be caught by the scan.
    let samples: &[(Effect, &str)] = &[
        (Effect::Env, "let v = env!(\"HOME\");"),
        (Effect::Env, "let v = option_env!(\"HOME\");"),
        (Effect::Env, "let v = std :: env :: var(\"HOME\");"),
        (Effect::Env, "let v = env ! (\"HOME\");"),
        (Effect::Env, "let v = env![\"HOME\"];"),
        (Effect::Env, "let v = env!{\"HOME\"};"),
        (Effect::Env, "let v = option_env ! [\"HOME\"];"),
        (Effect::Env, "let v = std::env /*x*/ :: var_os(\"HOME\");"),
        (Effect::Clock, "let t = chrono::Utc::now();"),
        (Effect::Clock, "let t = Utc :: now();"),
        (Effect::Clock, "let t = std :: time :: SystemTime :: now();"),
        (Effect::Fs, "let f = std :: fs :: read(\"x\");"),
        (
            Effect::Process,
            "let c = std :: process :: Command :: new(\"x\");",
        ),
        // Env entry points other than `var`, plain and spaced.
        (Effect::Env, "let a: Vec<_> = env::args().collect();"),
        (Effect::Env, "let d = env :: temp_dir();"),
        (Effect::Env, "let d = env::current_dir();"),
        // Compile-time file reads are fs access.
        (Effect::Fs, "let s = include_str!(\"secret.txt\");"),
        (Effect::Fs, "let b = include_bytes![\"secret.bin\"];"),
        (Effect::Fs, "include!(\"generated.rs\");"),
        (Effect::Fs, "let s = include_str ! (\"secret.txt\");"),
        // Clock read that never spells `SystemTime::now`.
        (Effect::Clock, "let e = std::time::UNIX_EPOCH.elapsed();"),
        // Process access through a plain `use std::process;`.
        (Effect::Process, "let p = process::id();"),
        (Effect::Process, "process :: exit(1);"),
    ];
    for (effect, sample) in samples {
        assert!(
            effect_detected(*effect, sample).is_some(),
            "{effect:?} bypass not caught: {sample}"
        );
    }
    // Look-alike names are not the real effect: the identifier
    // boundary must keep these from matching.
    let lookalikes: &[(Effect, &str)] = &[
        (Effect::Env, "let v = some_env!(\"HOME\");"),
        (Effect::Env, "let v = my_env::var(\"HOME\");"),
        (Effect::Fs, "let s = my_include_str!(\"x\");"),
        (Effect::Process, "let p = my_process::id();"),
    ];
    for (effect, sample) in lookalikes {
        assert!(
            effect_detected(*effect, sample).is_none(),
            "{effect:?} look-alike wrongly flagged: {sample}"
        );
    }
}

#[test]
fn every_need_is_covered_by_a_declared_adapter() {
    // A declared need with no adapter touching it and no indirect
    // declaration is unchecked coverage: the manifest claims an
    // effect nothing accounts for. Coverage must be exact.
    let table: BTreeMap<&str, &[Effect]> = declared_adapters().iter().copied().collect();
    for module in Module::ALL {
        let manifest = module.manifest();
        for need in manifest.needs {
            assert!(
                manifest
                    .adapters
                    .iter()
                    .any(|a| table.get(a).is_some_and(|fx| fx.contains(need)))
                    || manifest.indirect.contains(need),
                "{} needs {} but no adapter covers it and it is not indirect",
                module.name(),
                need.name()
            );
        }
    }
}

#[test]
fn no_hidden_side_effects_outside_declared_adapters() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let declared: BTreeMap<&str, &[Effect]> = declared_adapters().iter().copied().collect();

    // Declared adapter files must exist, so declarations cannot rot.
    for path in declared.keys() {
        assert!(
            root.join(path).is_file(),
            "declared adapter missing: {path}"
        );
    }

    let mut files = Vec::new();
    collect_rs(&root.join("src"), &mut files);
    collect_rs(&root.join("crates"), &mut files);
    // A root build script runs at build time with full fs/env/
    // process access, so it is production source for this gate:
    // adding one must declare its effects like any adapter.
    // (`crates/*/build.rs` is already covered by the crates scan.)
    let build_rs = root.join("build.rs");
    if build_rs.is_file() {
        files.push(build_rs);
    }
    assert!(
        files.len() > 20,
        "scan must cover the tree: {}",
        files.len()
    );

    let mut violations = Vec::new();
    for file in files {
        let rel = file
            .strip_prefix(root)
            .expect("file under root")
            .to_string_lossy()
            .replace('\\', "/");
        let production = std::fs::read_to_string(&file).expect("read source");
        let allowed: &[Effect] = declared.get(rel.as_str()).copied().unwrap_or(&[]);
        for effect in Effect::ALL {
            if allowed.contains(&effect) {
                continue;
            }
            if let Some(pattern) = effect_detected(effect, &production) {
                violations.push(format!(
                    "{rel}: direct {} access via `{pattern}` is not declared; \
                     add it to the module manifest adapters or move it behind a declared adapter",
                    effect.name()
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "hidden side effects:\n{}",
        violations.join("\n")
    );
}
