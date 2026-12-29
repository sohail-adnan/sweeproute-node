//! C28 module-flag proofs at the node boundary. The registry logic
//! itself is unit-tested in `crates/sweeproute-modules`; these tests
//! prove the same clauses through the public registry the node uses.

use sweeproute_modules::{Module, ModuleSet};

#[test]
fn c28_all_and_minimal_module_sets() {
    let all = ModuleSet::resolve("", "").expect("all compiled modules");
    for module in Module::ALL {
        assert_eq!(all.is_enabled(module), module.compiled_in());
    }
    let minimal = ModuleSet::resolve(
        "merchant-api,invoice,watcher,sweeper,webhook,dashboard,escrow,backup,alerts,config-sync,jobs,analytics,payouts,remote-patch",
        "",
    )
    .expect("minimal module set");
    assert_eq!(minimal, ModuleSet::minimal());
    assert_eq!(minimal.route_paths().len(), 0);
    assert_eq!(minimal.worker_names().len(), 0);
}

#[test]
fn c28_disabled_module_has_no_routes_or_worker() {
    for module in Module::ALL {
        let set = ModuleSet::resolve(module.name(), "").expect("disable one module");
        assert!(!set.is_enabled(module));
        for route in module.routes() {
            assert!(!set.route_paths().contains(route), "{route}");
        }
        if let Some(worker) = module.worker() {
            assert!(!set.worker_names().contains(&worker), "{worker}");
        }
    }
}

#[test]
fn c28_runtime_disable_never_enables_absent() {
    // Every module named for enabling must be compiled in; in a build
    // without a module this same call is the startup failure. Unknown
    // and contradictory names always fail.
    assert!(ModuleSet::resolve("", "no-such-module").is_err());
    assert!(ModuleSet::resolve("watcher", "watcher").is_err());
    for module in Module::ALL {
        let result = ModuleSet::resolve("", module.name());
        assert_eq!(result.is_ok(), module.compiled_in(), "{}", module.name());
    }
}

#[test]
fn c28_cloud_outage_keeps_local_modules() {
    let set = ModuleSet::resolve("config-sync", "").expect("cloud outage set");
    assert!(!set.is_enabled(Module::ConfigSync));
    for module in Module::LOCAL_WITHOUT_CLOUD {
        assert_eq!(set.is_enabled(module), module.compiled_in());
    }
}
