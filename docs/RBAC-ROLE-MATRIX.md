# RBAC Role Matrix — Multi-Tenant SaaS Shape (Item K)

This document is the role matrix for the SweepRoute node. It is
kept in step with the only place permissions are decided:
`src/rbac.rs` (Casbin, typed `Role` / `Resource` / `Action`).
Permissions live **only** in Casbin/RBAC — a handler that checks
a role string inline is a defect (see Disagreement D3, fixed).

## The three levels

| Level | Who | Domain |
|---|---|---|
| PLATFORM | `root` on the node (bootstrap/platform role); named platform admins in the cloud control plane | Above tenants. On the node, `root` is still bound to its own tenant domain (fail-closed, D4). Cross-operator reach exists only in the cloud, only through named-admin audited paths. |
| OPERATOR (tenant owner) | `operator_admin` (and `root` acting inside its tenant) | `tenant:{tenant_id}` — full control of **its own tenant only**. Every query and every Casbin decision is scoped to the claims tenant; another operator's tenant is unreachable (tested). |
| MERCHANT (project-scoped) | `merchant_admin`, `project_lead`, `viewer` | `tenant:{tenant_id}:project:{project_id}`, granted **only** by a `user_project_memberships` row. No row means no grouping means deny. A merchant is a customer of the operator inside the operator's tenant; merchants never see each other. |

Unknown roles, resources or actions fail closed everywhere.

## Matrix

Legend: **R** read, **W** write (create/update/disable/enable/rotate
as the resource supports), **A** approve, **—** no access,
**own** = own project only, **tenant** = own tenant only.

| Resource | Platform (`root`) | Operator (`operator_admin`) | Merchant admin | Project lead | Viewer |
|---|---|---|---|---|---|
| Merchant (`merchant`) | tenant R/W | tenant R/W | own R/W | — | own R |
| Project (`project`) | tenant R/W | tenant R/W | own R/W | own R | own R |
| Invoice (`invoice`, incl. unified checkout records) | tenant R/W | tenant R/W | own R/W | own R + create | own R |
| User (`user`) | tenant R/W | tenant R/W | — | — | — |
| API key (`api_key`) | tenant R/W | tenant R/W | own R/W (incl. rotate) | — | own R |
| Sweep (`sweep`) | tenant R/W | tenant R/W | — | — | own R |
| Payout (`payout`) | tenant R/W/A | tenant R/W/A | own R/W + A (maker-checker: never own payout; enforced by the book) | — | own R |
| Remote patch (`remote_patch`) | tenant R/W | tenant R/W | — | — | — |
| Secret rotation (`secret_rotation`) | tenant R/W | tenant R/W | — | — | — |
| Collector (`collector`) | tenant R/W | tenant R/W | — | — | — |
| Card on-ramp (`card_onramp`) | tenant R/W | tenant R/W | — | — | — |
| Smart bridge (`smart_bridge`) | tenant R/W | tenant R/W | — | — | — |
| Fiat (`fiat`: sandbox + operator rails) | tenant R/W | tenant R/W | own R/W (merchant rail routes only) | own R | own R |
| Dashboard (`dashboard`) | tenant R | tenant R | own-tenant R (handler rule, PR 274) | own-tenant R | own-tenant R |
| Shopify (`shopify`) | tenant R/W | tenant R/W | — | — | — |
| Wallet (`wallet`: wallet registry entries) | tenant R/W | tenant R; merchant entries **read-only oversight** (D5) | own R/W | own R | own R |
| Rail identity (`rail_identity`: UPI VPA, IBAN, Pix, EMVCo accounts) | tenant R/W | tenant R; merchant accounts read-only oversight | own R/W | own R | own R |
| Fee record (`fee_record`: fee-pull ledger, fiat fee records) | tenant R | tenant R | own R | own R | own R |
| Policy (`policy`: signed-config wallet/fee policies) | tenant R/W | tenant R/W (local limits on own wallets; merchant wallets only via the signed-policy channel) | own R | own R | own R |
| File (`file`: exports / generated documents) | tenant R/W | tenant R/W | own R + create | — | own R |

Notes on surfaces that are not Casbin resources:

- **Unified checkout** (hosted/popup/link/partial checkout and
  the public fiat checkout) is a payer-facing surface with no
  session. It exposes exactly one invoice by its id, with honest
  payment states; it grants no list, no cross-invoice read, and
  no confirmation power. Confirmation stays with the account
  owner (operator for operator invoices, the merchant himself
  for merchant invoices).
- **Fee pulls** run against the operator's main wallet
  allowance (the responsible-party rule in the wallet registry);
  every pull writes a fee record naming merchant + invoice.
  Merchants read their own fee records; they cannot create,
  alter or delete them.
- **Files**: the node has no merchant file store. The `file`
  resource covers operator/merchant exports and generated
  documents (for example invoice PDFs from the export module),
  always produced from rows the caller may already read.

## Operator bounds (tested)

1. The operator **cannot confirm a merchant's fiat payment**.
   The merchant confirmation route is merchant-only
   (`rbac::authorize_project_merchant_only`), and the operator's
   tenant-scope confirmation is scoped to operator invoices in
   the database, so confirming a merchant invoice returns 404 —
   the same shape as a missing invoice. First proven by PR 293;
   re-verified by `merchant_rail_account_and_invoice_stay_in_the_merchants_own_scope`
   in `src/api/fiat_tests/tests.rs`.
2. The operator **cannot write through merchant routes at all**
   (403 on the merchant project routes), and cannot mutate a
   merchant's wallet or rail identity directly. Merchant wallet
   limits and pauses reach the node only through the signed
   policy channel (`SignedWalletPolicy`, scope-matched and
   epoch-checked in the wallet registry).
3. The operator has **no reach into another operator's tenant**:
   tenant-scoped lists return empty and direct-id reads return
   404 across tenants (tested for fiat rail accounts and
   invoices; project disable across tenants is refused in the
   RBAC HTTP tests).

## Merchant isolation (tested, real Postgres)

Against the CI Postgres service (`SWEEPROUTE_TEST_DATABASE_URL`),
never mocks — `src/api/fiat_tests/tests.rs` and
`src/api/rbac_tests/tests.rs`:

- Merchant B cannot read merchant A's fiat invoice by direct id
  (404 via B's own project path; 403 via A's project path).
- Merchant B cannot cancel or confirm A's invoice, nor attest
  A's rail account.
- Merchant B's invoice and rail-account lists are empty of A's
  rows; project lists hide projects without a membership.
- A merchant admin with no membership is denied every project
  action.
- The wallet registry enforces the same shape in its store:
  scoped reads hide other merchants' entries, scoped writes
  return `ScopeDenied`, and signed policies bind only at the
  exact scope they name.

## Code-vs-matrix disagreements found in the Item K audit

- **D1 — Viewer could read every resource.** The project-domain
  policy granted `viewer` Read on all 15 resources, including
  user administration, remote patch, secret rotation, collector,
  card on-ramp, smart bridge and shopify. Fixed: viewer reads
  the business-read set in the matrix above only.
- **D2 — Recent trains had no Casbin resources.** Wallets, rail
  identities, fee records, policies and files were not
  `Resource` values at all, so no Casbin decision could name
  them. Fixed: `wallet`, `rail_identity`, `fee_record`,
  `policy`, `file` added with the grants in the matrix.
- **D3 — Inline role check in a handler.** The fiat merchant
  gate parsed the role string itself to refuse operator roles.
  Permissions must live only in Casbin/RBAC. Fixed: the rule is
  `rbac::authorize_project_merchant_only`; the handler only
  calls it.
- **D4 — `root` and `operator_admin` share one tenant policy.**
  The platform level is not separated from the tenant-owner
  level inside the node's Casbin policy; both are bound to the
  claims tenant domain. Recorded, **not widened**: giving the
  node a cross-tenant role would break the fail-closed shape.
  Platform-above-tenant access exists only in the cloud, via
  named-admin audited paths (see the cloud mirror note).
- **D5 — Operator scope could directly change a merchant
  wallet's status** in the wallet registry (`WalletScope` may-
  touch treated the operator as owner of every entry). Fixed:
  `set_status_scoped` refuses operator-scope writes to merchant
  entries (`ScopeDenied`); the operator keeps read oversight,
  and merchant wallet limit/pause flows only through the
  signed-policy channel.
- **D6 — Casbin grants the operator `fiat` approve/update in
  his tenant**, which reads broader than the design ("operator
  oversight of merchant fiat is read-only"). The merchant-money
  protection is real but lives in the merchant-only gate plus
  the database scope on confirmation (operator confirm of a
  merchant invoice = 404). Named here so nobody mistakes the
  broad tenant grant for merchant-money power; the tested
  behaviour is the matrix above.

## Cloud mirror (summary; full note in the cloud repo)

The cloud wallet mirror is keyed by operator, then merchant,
then wallet. An operator's mirror view shows only his own
tenant (his wallets + his merchants' wallets); cross-operator
reads are refused. Platform admins see across operators only
through the named-admin paths (`list_wallets`,
`set_wallet_limit`, `set_wallet_paused`), each audited with the
real admin actor. The cloud holds no funds, keys or secrets —
identifiers and status only.
