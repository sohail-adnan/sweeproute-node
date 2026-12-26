# Vocabulary rename plan (post-pilot, no breaking rename now)

Status: plan only, 2026-12-26. Naming is frozen until the operator pilot
ends. This document changes no code, schema, route, wire field, or stored
string. It exists so the rename, when approved, is one measured migration
story instead of a search-and-replace accident.

Canonical vocabulary (STD-6): **merchant** receives the net amount,
**invoice** is one payment obligation and its deposit address, **operator**
is the optional fee collector.

## Inventory at node main 0d02d97 (2026-12-26, refreshed in review)

Whole-word counts including plurals, code + docs + web + migrations,
excluding vendored code, lockfiles, and this plan itself. Identifier counts are the breaking
surface; prose counts are not.

| Repo | tenant(s) | project(s) | merchant(s) | invoice(s) |
|---|---|---|---|---|
| sweeproute-node | 64 in 15 files | 118 in 16 files | 47 | 57 |
| sweeproute-cloud | 2 (docs only) | 2 (docs only) | 45 | 466 |
| sweeproute-core | 4 (docs/comments) | 4 (docs/comments) | 27 | 15 |
| sweeproute-contracts | 2 (docs only) | 2 (docs only) | 59 | 10 |

Node identifier surface (src + migrations + web): `tenant_id` 172,
`project_id` 86, `projects` 47, `tenant` 32, `project` 37, `tenants` 13,
`tenant_name` 5, `projectId` 5, `project_lead` 3 (stored role string),
`/api/projects` routes, `tenantName`/`projectCount` JSON fields,
`project.created` audit-event string. Top files: `src/api.rs`,
`src/db.rs`, `src/api/tests.rs`, `src/db/webhooks.rs`, `src/sweeper.rs`,
`migrations/0001_init.sql`,
`web/app.js`, `web/index.html`, `scripts/smoke_test.py`.

Cloud, core, and contracts need no rename: their tenant/project hits are
the STD-6 mapping sentence itself. The whole job is node.

## The mapping is not one-to-one (decide before renaming)

STD-6 says node tenant/project map to merchant, and payment maps to
invoice. That is correct for prose, but the stored entities are two
different things and neither is an invoice:

- `tenants` is the account that owns users, roles, sessions, and the
  operator collector. In canonical words this is the **operator**
  account, not the merchant.
- `projects` is the merchant's storefront scope: it owns invoices,
  webhook settings, API keys, and chain configuration. In canonical
  words this is the **merchant**.
- An invoice already exists under a project. Renaming project to
  invoice would collide with the real invoice entity and break the
  salt-binding story (`C9.I1`: salt binds project/tenant).

So the post-pilot decision for Sohail is: tenant -> operator account,
project -> merchant, payment -> invoice (already done in new work).
If he prefers tenant -> merchant and project -> merchant store, that is
also workable, but it must be chosen once, in writing, before phase 2.
No phase below renames anything until that decision exists.

## Phases (each its own PR, after the pilot)

1. **Prose and UI labels only.** Dashboard text, docs, error messages,
   and new clause/issue/PR wording use merchant/invoice/operator.
   No identifiers, routes, JSON fields, or stored strings change.
   Proof: existing test suite green, docs-match probe green.
2. **Additive API aliases.** Add canonical routes/fields next to the
   legacy ones (for example a merchant route aliasing the project
   route, canonical JSON fields emitted alongside legacy fields).
   Legacy names keep working. Proof: contract tests assert both names
   return identical data; OpenAPI snapshot shows both, legacy marked
   deprecated with a removal date.
3. **Internal code rename.** Rust types, functions, and variables move
   to canonical names behind the unchanged wire/schema names, using
   serde rename attributes where a struct field is serialized.
   Proof: golden vectors, salt derivation, and webhook payloads are
   byte-identical before and after (existing golden tests, unchanged).
4. **Schema migration (breaking, maintenance window).** One migration
   renames tables/columns (`tenants`, `projects`, `tenant_id`,
   `project_id`) and the stored `project_lead` role string, with a
   tested rollback migration and a backup/restore drill first.
   Proof: migration up/down test on a copy of pilot data, row counts
   and foreign keys verified, restore drill passes.
5. **Remove legacy aliases.** After one release with deprecation
   warnings and zero legacy-route traffic in logs, delete the aliases
   from phase 2. Proof: log evidence of zero legacy use, contract
   tests updated, changelog entry for integrators.

## Never renamed

- Solidity ABI field `recipient` (frozen by the ABI; prose says merchant).
- Salt/order-id byte layouts (`sweeproute:v1:` preimages): renaming a
  concept must never rehash a deposit address.
- Historical migrations 0001-0009: they are history; phase 4 adds a new
  migration instead of editing old ones.
- Audit-event strings already stored (`project.created`): new events
  may use canonical names, old rows keep theirs.

## Gate

No phase starts before the pilot ends and Sohail approves the mapping
decision above. Each phase merges only on green CI plus independent
review, and phases 4-5 additionally need his explicit approval because
they are breaking.
