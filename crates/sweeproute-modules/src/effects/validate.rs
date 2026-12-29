//! Manifest validation for the module-effects registry,
//! split out of `effects.rs` for the file line cap: checks
//! every module manifest is complete and consistent with the
//! adapter table. Fails closed with the first problem named.

use super::{declared_adapters, Module, CORE_ADAPTERS};

/// Check every manifest is complete and consistent with the adapter
/// table. Fails closed with the first problem named.
pub fn validate_manifests() -> Result<(), String> {
    let table = declared_adapters();
    for (i, (path, effects)) in table.iter().enumerate() {
        if table[..i].iter().any(|(p, _)| p == path) {
            return Err(format!("adapter '{path}' declared twice"));
        }
        for (j, effect) in effects.iter().enumerate() {
            if effects[..j].contains(effect) {
                return Err(format!(
                    "adapter '{path}' declares effect '{}' twice",
                    effect.name()
                ));
            }
        }
        let owned = Module::ALL
            .into_iter()
            .any(|m| m.manifest().adapters.contains(path));
        if !owned && !CORE_ADAPTERS.contains(path) {
            return Err(format!(
                "adapter '{path}' is in no module manifest and is not a core adapter"
            ));
        }
    }
    // The reverse direction too: a core-adapter name with no table
    // entry is a stale declaration and fails closed.
    for (i, path) in CORE_ADAPTERS.iter().enumerate() {
        if CORE_ADAPTERS[..i].contains(path) {
            return Err(format!("core adapter '{path}' declared twice"));
        }
        if !table.iter().any(|(p, _)| p == path) {
            return Err(format!(
                "core adapter '{path}' has no declared-adapter entry"
            ));
        }
    }
    for module in Module::ALL {
        let manifest = module.manifest();
        if manifest.needs.is_empty() || manifest.failures.is_empty() || manifest.adapters.is_empty()
        {
            return Err(format!("module '{}' manifest is incomplete", module.name()));
        }
        for (i, need) in manifest.needs.iter().enumerate() {
            if manifest.needs[..i].contains(need) {
                return Err(format!(
                    "module '{}' declares need '{}' twice",
                    module.name(),
                    need.name()
                ));
            }
            if !manifest.failures.contains(&need.failure()) {
                return Err(format!(
                    "module '{}' needs '{}' but does not declare failure '{}'",
                    module.name(),
                    need.name(),
                    need.failure().name()
                ));
            }
        }
        for (i, effect) in manifest.indirect.iter().enumerate() {
            if manifest.indirect[..i].contains(effect) {
                return Err(format!(
                    "module '{}' declares indirect effect '{}' twice",
                    module.name(),
                    effect.name()
                ));
            }
            if !table.iter().any(|(_, effects)| effects.contains(effect)) {
                return Err(format!(
                    "module '{}' indirect effect '{}' has no declared adapter providing it",
                    module.name(),
                    effect.name()
                ));
            }
            if !manifest.needs.contains(effect) {
                return Err(format!(
                    "module '{}' indirect effect '{}' is not a declared need",
                    module.name(),
                    effect.name()
                ));
            }
        }
        for (i, failure) in manifest.failures.iter().enumerate() {
            if manifest.failures[..i].contains(failure) {
                return Err(format!(
                    "module '{}' declares failure '{}' twice",
                    module.name(),
                    failure.name()
                ));
            }
        }
        for (i, adapter) in manifest.adapters.iter().enumerate() {
            if manifest.adapters[..i].contains(adapter) {
                return Err(format!(
                    "module '{}' declares adapter '{adapter}' twice",
                    module.name()
                ));
            }
            let Some((_, effects)) = table.iter().find(|(p, _)| p == adapter) else {
                return Err(format!(
                    "module '{}' adapter '{adapter}' has no declared-adapter entry",
                    module.name()
                ));
            };
            {
                for effect in *effects {
                    if !manifest.needs.contains(effect) {
                        return Err(format!(
                            "module '{}' adapter '{adapter}' may touch '{}' which the module does not declare",
                            module.name(),
                            effect.name()
                        ));
                    }
                    if manifest.indirect.contains(effect) {
                        return Err(format!(
                            "module '{}' effect '{}' is both direct in '{adapter}' and indirect",
                            module.name(),
                            effect.name()
                        ));
                    }
                }
            }
        }
        // Exact needs coverage: every need is direct in one of the
        // module's adapters or declared indirect. An uncovered need
        // is unchecked coverage and fails closed.
        for need in manifest.needs {
            let direct = manifest.adapters.iter().any(|adapter| {
                table
                    .iter()
                    .find(|(p, _)| p == adapter)
                    .is_some_and(|(_, effects)| effects.contains(need))
            });
            if !direct && !manifest.indirect.contains(need) {
                return Err(format!(
                    "module '{}' needs '{}' but no adapter covers it and it is not declared indirect",
                    module.name(),
                    need.name()
                ));
            }
        }
    }
    Ok(())
}
