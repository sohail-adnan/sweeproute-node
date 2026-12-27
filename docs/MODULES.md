# Modules and feature flags

The operator node is one binary with optional modules. Every module has
a Cargo feature with the same name, and the registry crate
`crates/sweeproute-modules` is the single place that lists each
module's routes, worker and owned migrations.

| Module | Routes when on | Worker | Compile-time dependency removed when off |
| --- | --- | --- | --- |
| merchant-api | `/api/v1/invoices` | none | none yet |
| invoice | `/api/payments`, checkout and QR | none | QR encoder (`qrcode`) |
| watcher | `/api/watcher/status` | watcher | watcher worker and status handler |
| sweeper | sweep and sweep-settings routes | sweeper | sweeper worker, sweep API and db sweep layer |
| webhook | webhook config and delivery routes | webhook | webhook worker, config API and db webhook layer |
| dashboard | `/api/overview` and the web app | none | embedded web assets and mime guessing |
| escrow | `/api/escrow` | none | escrow read code |
| backup | `/api/backup/status` | backup | backup verification worker and status route; creating backups stays `docker/backup.sh` |
| alerts | `/api/alerts` | alerts | alerts evaluation worker and route |
| config-sync | `/api/cloud/status` | none | none yet |

Health, authentication and project records are core and always mount.

## Turning a module off

At build time, build with only the modules you want. For example, a
minimal node with no optional module is
`cargo build --release --no-default-features`, and a node with only the
merchant API and invoice modules is
`cargo build --release --no-default-features --features merchant-api,invoice`.

At run time, set `SWEEPROUTE_DISABLED_MODULES` to a comma-separated list
such as `dashboard,escrow`. A disabled module mounts no routes and
spawns no worker. Runtime configuration can never enable a module that
was not compiled into the binary. Naming an absent module in
`SWEEPROUTE_ENABLED_MODULES`, naming an unknown module, or naming one
module as both enabled and disabled stops startup with a clear error.

## Cloud outage

The cloud control plane is only the config-sync module. If the cloud is
unreachable or config-sync is off, the local merchant API, invoice
creation, watcher, sweeper and webhook queue keep working, because
settlement is on chain and this node is the single point of contact for
its merchants. The dashboard overview reports standalone instead of
probing the cloud when config-sync is off.

## Migrations

The registry records which module owns each migration. The shared
schema migrations still all run on every build, because skipping one on
an existing database is not safe and an unused table is harmless.

## Compile-time removal

Turning watcher, sweeper or webhook off at compile time removes its
worker, routes, handlers and database layer from the binary, not
only its runtime switch. Shared code that other modules need lives
outside those modules: chain RPC configuration in `src/rpc.rs`,
payment status in the ledger, webhook URL policy in `src/ssrf.rs`.
Project records and webhook secret references are core, so a project
keeps its webhook configuration while the webhook module is off.
Shared schema migrations still all run on every build (see above).
`tests/modular_removal_gate.rs` and the CI feature matrix prove the
gating and that every single-module build compiles.
