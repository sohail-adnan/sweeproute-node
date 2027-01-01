// Frontend visual proof for CI (DESIGN rule 6.3): serves the built app
// (web/dist) with the node's SPA-fallback behaviour plus fixture answers
// for the API routes the pages read, then runs the 4-cell
// Playwright proof (desktop + mobile x light + dark) over the Overview
// page, the component catalogue and the standalone Login and Setup
// pages (packet F1), the Money Core pages (packet F2): Invoices,
// Create invoice, Transactions, Sweeps, Watcher and Escrow, the
// Merchants and Projects pages (packet F3): Merchants, Add merchant,
// Create project, Projects and Sweep settings, and the Overview
// remainders, Connect and Admin pages (packet F4): Health, Alerts,
// Backup, Cloud link, API keys, Webhooks, Deliveries, Users, Security
// and Settings, and the off-ramp pages (packet F5): Wallet balance
// and Conversions. Story N6 adds the Integrations console: four
// cells against the Whop/Shopify/bridge/patch fixtures above, and
// its desktop-light cell picks the Acme project in the Whop
// section and lands on the served payout target. The Login
// and Setup cells carry per-page route fixtures for the boot probe,
// and their desktop-light cells also run the real form flows: a
// refused sign-in shows the plain-English line, a good sign-in and a
// completed setup land on the Overview page. The Create invoice and
// Sweeps desktop-light cells run their submit flows against an
// intercepted create/trigger answer, and the F3 desktop-light cells
// run the merchant remove/enable actions, the merchant create form
// and the sweep-settings save against intercepted answers. The F4
// desktop-light cells run the collector veto, the API-key rotation,
// the webhook save, the delivery retry, the user invite, the
// two-factor setup and verify, and the settings theme flip and
// shortcut navigation against intercepted answers. The Wallet
// balance desktop-light cell runs the convert flow against an
// intercepted create answer and the sign step against an injected
// fake browser wallet, landing on the Conversions page. After the
// per-page cells, every cell also runs the navigation journey
// (NAV-CLOSE packet): a real sign-in, then movement between
// screens by clicking the rail, the bottom nav and the menu sheet
// — never by address — ending in a sign-out through the shell.
// Story C1 adds the cloud edition's operator list, create and detail
// screens using the deployed Worker's operator response shapes. Story
// C3 adds the cloud edition's cells: a second fixture server
// serves the built cloud edition (web/dist-cloud) with the cloud
// Worker's documented admin shapes, and the Region switches,
// Signed config and Licence screens are proven in four cells each
// from a signed-out deep link, through the cloud login, and across
// a hard refresh (which ends the in-memory cloud session by
// design); the desktop-light cloud cells run the set/clear,
// publish-refused-then-accepted and revoke flows.
// Story N1 re-proves the Money Core pages on the unified standard:
// the six pages keep their four cells, and the desktop-light cells
// gain the two action flows F2 did not drive — the Invoices page's
// Create invoice button landing on the Create invoice form, and
// the Escrow claim against an injected fake browser wallet landing
// on the confirmed line (Create invoice and Sweeps already had
// their submit flows; Transactions and Watcher have no action).
// Story N2 re-proves the checkout surfaces on the unified standard:
// both surfaces keep their four cells, and the public pay page's
// desktop-light cell gains the action flow E1 did not drive — the
// QR mode toggle landing on the address-only warning (the unified
// checkout already had its choose-step flow).
// Story N3 re-proves the Merchants and Projects surfaces on the
// unified standard: the seven re-homed pages keep their four cells
// and their F3/F4 flows, the Create project and Projects
// desktop-light cells gain the two flows F3 did not drive — the
// shared form's create submit landing on the shown-once secrets
// block, and the Projects row's View project button landing on the
// Project detail screen — and the Project detail screen the story
// completes (the single-project read, GET /api/projects/{id},
// unbound since F3) is proven in four cells against an intercepted
// detail answer in the record's real shape.
// Story N4 re-proves the Wallet balance and Conversions surfaces
// on the unified standard (their four cells and the convert/sign
// flow stand) and adds the Wallet registry screen: four cells
// against the registry fixtures in the records' real shapes, and
// a desktop-light flow that opens one wallet's detail through the
// single-wallet read and registers a new operator wallet against
// an intercepted create answer. The fee_owed list and the
// fee-sweep attempts view stay planned on that screen — no route
// serves them yet (attempts: foundation defect G-6) — and the
// proof asserts nothing about rows that do not exist.
// Story N7 adds the Channels screen: four cells against the
// Gmail and outbox fixtures, and its desktop-light cell picks
// the Acme project in the merchant Gmail section and lands on
// that merchant's served connection.
// Story N8 adds the Risk and operations screen: four cells
// against the blacklist, funnel and off-ramp fixtures (the
// N8-family screens — Health, Alerts, Backup and Cloud link —
// keep their F4 cells above), and its desktop-light cell runs
// the pause, approve-change, job-detail, Safe-proposal and
// unified-checkout flows against intercepted answers.
// Story C5 adds the Audit log screen to the cloud cells: four
// cells against the deployed Worker's audit-log fixture in
// admin.rs's real shape (cursor-paged, newest first), and its
// desktop-light flow follows the cursor to page two and runs a
// search against an intercepted answer in the U3 search port's
// shape ({ results: [{ seq, actor, action, detail }] }); the
// undeployed-search degradation is covered by the screen's unit
// tests, not faked here.
// Story C6 adds the Secret status screen to the cloud cells: four
// cells against the credential-health fixture in the deployed
// cloud Worker's real shape (rows carry a fingerprint, which the
// screen must never render); the desktop-light flow proves the
// fingerprint string appears nowhere in the page text.
// Story C2 adds the Scoped keys screen to the cloud cells: four
// cells against the operator-keys fixture in the deployed Worker's
// real shape (metadata only on the list); the desktop-light flow
// issues a key against an intercepted 201 answer and proves the
// issued secret material renders exactly once on the page, then
// revokes the active fixture key through the confirm dialog
// against an intercepted DELETE answer.
// Story U3 proves the shared merchant-data search control in the
// invoices, transactions, merchants, projects, deliveries, RBAC
// audit, and fiat invoice list cells.
// Defect WA-1 adds one not-found cell per edition after the cloud
// cells: a deliberately unknown path under each edition's mount
// must render the designed NotFound screen, never React Router's
// raw default error page.
// Exits non-zero on any page error.
//
// Run from the repo root after `cd web && npm run build` and
// `npm run build:cloud`:
//   node qa/frontend-proof.mjs
// Playwright is resolved from web/node_modules (the CI job installs it
// there with `npm i --no-save playwright` + `npx playwright install
// chromium`). Screenshots land in qa-screenshots/frontend/.
import { createServer } from 'node:http';
import { mkdirSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(fileURLToPath(import.meta.url), '..', '..');
const DIST = join(root, 'web', 'dist');
const OUT = join(root, 'qa-screenshots', 'frontend');
mkdirSync(OUT, { recursive: true });

const require = createRequire(join(root, 'web', 'package.json'));
const { chromium } = require('playwright');

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.svg': 'image/svg+xml',
  '.json': 'application/json',
  '.png': 'image/png',
  '.ico': 'image/x-icon',
};

// Fixture shapes are the real API shapes; the payment is the known
// 10.00 USDC split (8.70 / 0.20 / 1.10).
const FIXTURES = {
  '/health': { status: 'ok', postgres: true, chains: [84532, 97] },
  '/api/rbac/me': {
    role: 'operator_admin',
    permissions: [
      { resource: 'invoice', action: 'read' },
      { resource: 'merchant', action: 'create' },
      { resource: 'project', action: 'read' },
      { resource: 'api_key', action: 'read' },
      { resource: 'fiat', action: 'read' },
      { resource: 'policy', action: 'read' },
    ],
  },
  '/api/search': {
    results: [
      { docId: 'p1', merchantDomain: 'acme.example', kind: 'project', title: 'Acme Store', body: '', score: 1 },
      { docId: 'pay-1', merchantDomain: 'acme.example', kind: 'payment', title: 'inv-1001', body: '', score: 1 },
      { docId: 'd1', merchantDomain: 'acme.example', kind: 'delivery', title: 'invoice.paid', body: '', score: 1 },
    ],
  },
  '/api/overview': {
    user: { email: 'operator@sweeproute.test', role: 'operator_admin' },
    tenant: { name: 'Acme Payments', mode: 'hybrid', operatorCollector: '0x1111111111111111111111111111111111111111' },
  },
  '/api/projects': {
    projects: [
      {
        id: 'p1',
        name: 'Acme Store',
        recipientAddress: '0x4444444444444444444444444444444444444444',
        feePayerMode: 'merchant_absorbs',
        webhookUrl: 'https://merchant.example/webhook',
        operatorFeeBps: 200,
        disabledAt: null,
      },
      {
        id: 'p2',
        name: 'Old Store',
        recipientAddress: '0x5555555555555555555555555555555555555555',
        feePayerMode: 'customer_pays',
        webhookUrl: null,
        operatorFeeBps: 0,
        disabledAt: '2026-12-01T00:00:00Z',
      },
    ],
  },
  '/api/payments': {
    payments: [
      {
        id: 'pay-1',
        projectId: 'p1',
        status: 'complete',
        expectedAmount: '10000000',
        receivedAmount: '10000000',
        depositAddress: '0x2222222222222222222222222222222222222222',
        netAmount: '8700000',
        operatorFee: '200000',
        platformFee: '1100000',
        tokenDecimals: 6,
        tokenSymbol: 'USDC',
        orderId: 'inv-1001',
        chainId: 84532,
      },
    ],
  },
  // Money Core fixtures (packet F2): the real API shapes for the
  // sweeps, watcher and escrow routes.
  '/api/sweeps': {
    batches: [
      {
        id: '12345678-abcd-4abc-8abc-0123456789ab',
        chainId: 84532,
        status: 'queued',
        calldata: '0xdeadbeef',
        totalGross: '20000000',
        txHash: null,
        itemCount: 2,
      },
      {
        id: '87654321-abcd-4abc-8abc-0123456789ab',
        chainId: 97,
        status: 'submitted',
        calldata: null,
        totalGross: '10000000',
        txHash: '0xhashfromwallet',
        itemCount: 1,
      },
    ],
  },
  '/api/watcher/status': {
    chains: [
      {
        chainId: 84532,
        rpcConfigured: true,
        confirmationsRequired: 3,
        lastProcessedBlock: 12345,
        lastError: null,
        integrityVerified: true,
        integrityError: null,
      },
      {
        chainId: 56,
        rpcConfigured: false,
        confirmationsRequired: 0,
        lastProcessedBlock: 0,
        lastError: null,
        integrityVerified: false,
        integrityError: null,
      },
    ],
  },
  '/api/escrow': {
    rows: [
      {
        chainId: 84532,
        factory: '0x2222222222222222222222222222222222222222',
        beneficiary: '0x1111111111111111111111111111111111111111',
        label: 'Project Acme Store',
        tokenSymbol: 'USDC',
        tokenDecimals: 6,
        pending: '5000000',
        rpcConfigured: true,
        readError: null,
      },
    ],
  },
  // Merchants and Projects fixtures (packet F3): a full sweep
  // setting row for the first project, in the real API shape.
  '/api/projects/p1/sweep-settings': {
    settings: [
      {
        id: 's1',
        projectId: 'p1',
        chainId: 84532,
        tokenAddress: "0x036cbd53842c5426634e7929541ec2318f3dcf7e",
        tokenSymbol: 'USDC',
        tokenDecimals: 6,
        addressActivationBalance: '0',
        minSweepAmount: '5000000',
        maxSweepWaitSecs: 21600,
        feeStatus: 'live',
        contractRateBps: 100,
      },
    ],
  },
  '/api/projects/p2/sweep-settings': { settings: [] },
  '/api/cloud/status': { healthy: true },
  // Overview remainders, Connect and Admin fixtures (packet F4):
  // the real API shapes for the alerts, backup, collector audit,
  // deliveries and users routes.
  '/api/alerts': {
    alerts: [{ kind: 'backup_stale', severity: 'high', message: 'The newest backup is too old.' }],
  },
  '/api/backup/status': {
    directory: '/var/backups/sweeproute',
    newestFile: 'node-2026-12-30.sql.gz',
    newestAgeSecs: 7200,
    maxAgeSecs: 86400,
    fresh: true,
    verified: true,
    detail: 'Backup verified against its checksum.',
  },
  '/api/platform-collector/audit': {
    entries: [{ event: 'collector_change_announced', chainId: 84532, epoch: 3 }],
  },
  '/api/webhooks/deliveries': {
    deliveries: [
      {
        id: 'd1',
        projectId: 'p1',
        eventType: 'payment_complete',
        attempts: 3,
        status: 'failed',
        lastHttpStatus: 500,
        lastError: 'connection refused',
      },
      {
        id: 'd2',
        projectId: 'p1',
        eventType: 'payment_complete',
        attempts: 1,
        status: 'delivered',
        lastHttpStatus: 200,
        lastError: null,
      },
    ],
  },
  '/api/users': {
    users: [
      { id: 'u1', email: 'root@sweeproute.test', role: 'root', totpEnabled: true },
      { id: 'u2', email: 'viewer@sweeproute.test', role: 'viewer', totpEnabled: false },
    ],
  },
  // Central configuration (story N9): the real GET
  // /api/settings/config shape, trimmed to four rows — an
  // environment-set value, one writable unset value, one
  // secret-bearing key shown by set state only, and the three
  // excluded proposed-extension groups.
  '/api/settings/config': {
    configFile: '/srv/node/node.toml',
    entries: [
      {
        key: 'PORT',
        group: 'server',
        kind: 'integer',
        secret: false,
        isSet: true,
        value: '8080',
        source: 'environment',
        pendingValue: null,
        pendingSet: null,
        appliesAt: 'restart',
        writable: false,
        writeBlockedReason:
          'This key is set in the environment, which overrides the configuration file at load; change it in the deployment environment.',
      },
      {
        key: 'BACKUP_DIR',
        group: 'backup',
        kind: 'string',
        secret: false,
        isSet: false,
        value: null,
        source: 'default',
        pendingValue: null,
        pendingSet: null,
        appliesAt: 'restart',
        writable: true,
        writeBlockedReason: null,
      },
      {
        key: 'SENTRY_DSN',
        group: 'telemetry',
        kind: 'string',
        secret: true,
        isSet: true,
        value: null,
        source: 'environment',
        pendingValue: null,
        pendingSet: false,
        appliesAt: 'restart',
        writable: false,
        writeBlockedReason:
          'Secret-bearing keys are never written through this surface; set them through the secret manager or the deployment environment.',
      },
    ],
    excludedGroups: [
      {
        id: 'module-switches',
        label: 'Module enable and disable switches',
        keys: ['SWEEPROUTE_ENABLED_MODULES', 'SWEEPROUTE_DISABLED_MODULES'],
        reason:
          "Awaiting the owner's decision on the proposed screens (control map: proposed extensions of story N9).",
      },
      {
        id: 'limiter-parameters',
        label: 'Rate limiter and creation wait parameters',
        keys: ['CREATION_WAIT_MAX_SECS', 'CREATION_WAIT_PER_KEY_CAP', 'CREATION_WAIT_GLOBAL_CAP'],
        reason:
          "Awaiting the owner's decision on the proposed screens (control map: proposed extensions of story N9).",
      },
      {
        id: 'chain-rpc-endpoints',
        label: 'Chain RPC endpoints',
        keys: ['BASE_RPC_URL', 'BASE_SEPOLIA_RPC_URL', 'BSC_RPC_URL', 'BSC_TESTNET_RPC_URL'],
        reason:
          "Awaiting the owner's decision on the proposed screens (control map: proposed extensions of story N9).",
      },
    ],
  },
  // Off-ramp fixtures (packet F5): the real API shapes for the
  // first project's connection, balances and jobs routes. The key
  // reference is assembled from fragments (a reference, never a
  // key) so no key-shaped literal sits in this file.
  '/api/projects/p1/offramp/connection': {
    connection: {
      id: 'c1',
      exchangeProfile: 'bitoasis-sandbox',
      baseUrl: 'https://sandbox.example/api',
      apiKeyRef: 'secret://' + 'file/proof-exchange-key',
      bankWalletEntryId: 'bank-entry-1',
      exchangeBankId: 'bank-9',
      fiatCurrency: 'AED',
      sellRule: 'market',
      limitFloorRate: null,
      dailyCapMinor: null,
      status: 'active',
      pendingChange: null,
    },
  },
  '/api/projects/p1/offramp/balances': {
    balances: [
      {
        entryId: 'w1',
        asset: 'USDC',
        network: 'base',
        walletAddress: '0x7777777777777777777777777777777777777777',
        chainId: 84532,
        tokenAddress: "0x036cbd53842c5426634e7929541ec2318f3dcf7e",
        decimals: 6,
        rawBalanceMinor: 30000000,
        availableBalanceMinor: 25500000,
        note: "available is the contract wallet's own figure: raw balance minus fees its code has accrued",
      },
    ],
  },
  '/api/projects/p1/offramp/jobs': {
    jobs: [
      {
        id: 'j1',
        projectId: 'p1',
        walletEntryId: 'w1',
        walletAddress: '0x7777777777777777777777777777777777777777',
        chainId: 84532,
        asset: 'USDC',
        network: 'base',
        decimals: 6,
        amountMinor: 25500000,
        fiatCurrency: 'AED',
        stage: 'credited',
        failedStage: null,
        failureReason: null,
        depositAddress: '0x9999999999999999999999999999999999999999',
        depositMemo: null,
        estimateRate: null,
        estimateFiatMinor: 9300,
        estimateFeeMinor: 100,
        transferTxHash: '0xabc123',
        exchangeDepositId: 'dep-1',
        creditedAmountMinor: 25500000,
        sellOrderId: null,
        grossFiatMinor: null,
        tradingFeeFiatMinor: null,
        netFiatMinor: null,
        withdrawalId: null,
        withdrawalFeeFiatMinor: null,
        finalFiatMinor: null,
        createdAt: 1767000000,
        updatedAt: 1767000000,
      },
      {
        id: 'j2',
        projectId: 'p1',
        walletEntryId: 'w1',
        walletAddress: '0x7777777777777777777777777777777777777777',
        chainId: 84532,
        asset: 'USDC',
        network: 'base',
        decimals: 6,
        amountMinor: 10000000,
        fiatCurrency: 'AED',
        stage: 'completed',
        failedStage: null,
        failureReason: null,
        depositAddress: '0x9999999999999999999999999999999999999999',
        depositMemo: null,
        estimateRate: null,
        estimateFiatMinor: 3600,
        estimateFeeMinor: 40,
        transferTxHash: '0xdef456',
        exchangeDepositId: 'dep-2',
        creditedAmountMinor: 10000000,
        sellOrderId: 'ord-7',
        grossFiatMinor: 3650,
        tradingFeeFiatMinor: 15,
        netFiatMinor: 3625,
        withdrawalId: 'wd-3',
        withdrawalFeeFiatMinor: 10,
        finalFiatMinor: 3625,
        createdAt: 1766900000,
        updatedAt: 1766950000,
      },
    ],
  },
  // Wallet-registry fixtures (story N4): the real API shapes for
  // the operator wallets, one merchant's wallets, the fee pulls
  // (one settled by a fee sweep, one still accrued and owed) and
  // the registry audit.
  '/api/wallet-registry/wallets': {
    wallets: [
      {
        id: 'op-main-base',
        scope: { scope: 'operator' },
        kind: { kind: 'stablecoin', chain: 'base' },
        identifier: '0x1111111111111111111111111111111111111111',
        currency: 'USDC',
        status: 'active',
        verification: { evidence: 'attestation', by: 'operator', at: 1767000000 },
        limitMinor: null,
        allowanceCapMinor: 10000000,
        allowanceRemainingMinor: 8988000,
        allowanceReportingEnabled: false,
        policyEpoch: 0,
        verificationLabel: 'attested',
        statusName: 'active',
      },
    ],
  },
  '/api/projects/p1/wallet-registry/wallets': {
    wallets: [
      {
        id: 'merchant-a-upi',
        scope: { scope: 'merchant', merchantId: 'p1' },
        kind: { kind: 'fiat', rail: 'upi' },
        identifier: 'merchant@okhdfcbank',
        currency: 'INR',
        status: 'verified',
        verification: { evidence: 'none' },
        limitMinor: 500000,
        allowanceCapMinor: null,
        allowanceRemainingMinor: null,
        allowanceReportingEnabled: false,
        policyEpoch: 2,
        verificationLabel: 'unverified',
        statusName: 'verified',
      },
    ],
  },
  '/api/wallet-registry/fee-pulls': {
    feePulls: [
      {
        seq: 1,
        walletId: 'op-main-base',
        payerParty: 'operator-1',
        merchantId: 'p1',
        invoiceId: 'inv-1',
        amountMinor: 1012000,
        fx: { provider: 'proof-fx', rateDate: '2026-12-30', fetchedAt: 1767000000, rate: '83.250000' },
        source: 'fiatAllowancePull',
        settlement: { sweepTxRef: 'sweep-tx-1', settledAt: 1767100000 },
        at: 1767000100,
      },
      {
        seq: 2,
        walletId: 'op-main-base',
        payerParty: 'operator-1',
        merchantId: null,
        invoiceId: null,
        amountMinor: 250000,
        fx: null,
        source: 'cryptoSweepAccrual',
        settlement: null,
        at: 1767000200,
      },
    ],
  },
  // Fiat-rails fixtures (story N5): the region switch states as
  // GET /api/fiat/regions serves them (upi on from the cloud-signed
  // config, spei off from the cloud-signed config, khqr on from
  // the local fallback), one rail family's info shape, and the UPI
  // rail's accounts and invoices — one invoice held in fee_owed
  // (its payment arrived, its fee pull failed) and one confirmed.
  '/api/fiat/regions': {
    regions: [
      { region: 'upi', enabled: true, source: 'cloud' },
      { region: 'spei', enabled: false, source: 'cloud' },
      { region: 'khqr', enabled: true, source: 'local' },
    ],
  },
  '/api/fiat/sepa/info': {
    rail: 'sepa',
    feeReality: 'SEPA transfers settle at the bank rate.',
    automaticConfirmationSource: 'bank statement match',
  },
  '/api/fiat/emvco/info': {
    rails: [{ rail: 'promptpay', feeReality: 'PromptPay settles at the bank rate.' }],
    claimSource: 'payer claim',
    confirmationSource: 'operator confirmation',
    automaticConfirmation: false,
  },
  '/api/fiat/khqr/info': {
    rails: [{ rail: 'khqr', feeReality: 'Bakong settles at the bank rate.' }],
    claimSource: 'payer claim',
    confirmationSource: 'operator confirmation',
    automaticConfirmation: false,
  },
  '/api/fiat/europe/info': {
    rails: [{ rail: 'spayd', feeReality: 'SPAYD settles at the bank rate.' }],
    claimSource: 'payer claim',
    confirmationSource: 'operator confirmation',
    automaticConfirmation: false,
  },
  '/api/fiat/spei/info': {
    rails: [{ rail: 'spei', feeReality: 'SPEI settles at the bank rate.' }],
    claimSource: 'payer claim',
    confirmationSource: 'operator confirmation',
    automaticConfirmation: false,
  },
  '/api/fiat/egypt/info': {
    rails: [{ rail: 'egypt', feeReality: 'InstaPay settles at the bank rate.' }],
    claimSource: 'payer claim',
    confirmationSource: 'operator confirmation',
    automaticConfirmation: false,
  },
  '/api/fiat/gulf/info': {
    rails: [{ rail: 'aani', feeReality: 'Aani settles at the bank rate.' }],
    claimSource: 'payer claim',
    confirmationSource: 'operator confirmation',
    automaticConfirmation: false,
  },
  // Packet E2 fixtures: the exchange status exactly as
  // exchange_info serves it (sandbox and test-fixture
  // environments only, no live environment, no client
  // configured, the parked reason verbatim) and the FX provider
  // list with the handlers' attribution strings.
  '/api/fiat/exchange/info': {
    environments: ['sandbox', 'test-fixtures'],
    liveEnvironment: false,
    liveSandbox:
      'parked: no global exchange offers a sandbox/test API without account signup and KYC, which are out of scope; the missing step is an operator-owned KYC-completed exchange account with a trade-only API key issued inside it',
    clientConfigured: false,
  },
  '/api/fiat/fx/info': {
    providers: [
      {
        name: 'ecb',
        attribution:
          'Reference rates published by the European Central Bank (euro foreign exchange reference rates, daily feed). The ECB reference rates are for information purposes; they are not transaction rates.',
        keyRequired: false,
      },
      {
        name: 'frankfurter',
        attribution:
          'Rates served by the Frankfurter API (frankfurter.app), which republishes European Central Bank reference data.',
        keyRequired: false,
      },
    ],
  },
  '/api/fiat/rail-accounts': {
    railAccounts: [
      {
        id: 'acct-1',
        projectId: null,
        accountScope: 'operator',
        rail: 'upi',
        vpa: 'operator@okhdfcbank',
        payeeName: 'Operator Name',
        verificationStatus: 'verified',
        verificationMethod: 'operator_attestation',
        verifiedBy: 'operator@sweeproute.test',
        verifiedAt: '2026-12-30T00:00:00Z',
        createdAt: '2026-12-30T00:00:00Z',
      },
    ],
  },
  '/api/fiat/invoices': {
    invoices: [
      {
        id: 'inv-owed',
        projectId: null,
        accountScope: 'operator',
        externalRef: 'order-owed',
        rail: 'upi',
        amountFiatMinor: 50000,
        currency: 'INR',
        amountUsdMicros: 6000000,
        payeeName: 'Operator Name',
        payeeVpa: 'operator@okhdfcbank',
        txnRef: 'SR-OWED',
        status: 'fee_owed',
        confirmationState:
          "The payment arrived in the account owner's bank account, but the platform fee could not be collected yet, so this invoice is not confirmed. Confirmation completes once the fee pull succeeds.",
        upiPayload: null,
        payerUtr: 'UTR123',
        confirmationMethod: null,
        confirmedBy: null,
        confirmedAt: null,
        createdAt: '2026-12-30T00:00:00Z',
      },
      {
        id: 'inv-done',
        projectId: null,
        accountScope: 'operator',
        externalRef: 'order-done',
        rail: 'upi',
        amountFiatMinor: 25000,
        currency: 'INR',
        amountUsdMicros: 3000000,
        payeeName: 'Operator Name',
        payeeVpa: 'operator@okhdfcbank',
        txnRef: 'SR-DONE',
        status: 'operator_confirmed',
        confirmationState:
          'The operator confirmed receipt in his own bank account. This was a manual confirmation, recorded with actor and time.',
        upiPayload: null,
        payerUtr: 'UTR456',
        confirmationMethod: 'operator_manual_bank_app',
        confirmedBy: 'operator@sweeproute.test',
        confirmedAt: '2026-12-30T01:00:00Z',
        createdAt: '2026-12-30T00:00:00Z',
      },
    ],
  },
  // Integrations console (story N6): the Whop connection view for
  // the shared Acme project (connected, with its provisioned
  // payout target), the operator connection list, and the reads
  // the Shopify, smart-bridge and remote-patch sections open with.
  '/api/whop/connections': {
    connections: [
      {
        id: 'conn-1',
        projectId: 'p1',
        accountId: 'biz_123',
        apiKeyRef: 'secret://whop/api-key',
        webhookSecretRef: 'secret://whop/webhook',
        category: 'software',
        categoryNote: null,
        status: 'connected',
        termsVersion: 3,
        termsAcknowledgedAt: '2026-12-30T00:00:00Z',
        createdAt: '2026-12-30T00:00:00Z',
      },
    ],
  },
  '/api/projects/p1/whop/connection': {
    connection: {
      id: 'conn-1',
      projectId: 'p1',
      accountId: 'biz_123',
      apiKeyRef: 'secret://whop/api-key',
      webhookSecretRef: 'secret://whop/webhook',
      category: 'software',
      categoryNote: null,
      status: 'connected',
      termsVersion: 3,
      termsAcknowledgedAt: '2026-12-30T00:00:00Z',
      createdAt: '2026-12-30T00:00:00Z',
    },
    disclosure: 'Whop settles card payments to the merchant account.',
    disclosureVersion: 3,
    publishedFees: {
      cardDomestic: '2.9% + 30c',
      cardInternationalExtra: '1.5%',
      currencyConversionExtra: '1%',
      disputeFee: '15 USD',
      settlement: 'T+2',
      note: 'Fees are set by Whop.',
    },
    payoutTarget: {
      address: '0x5555555555555555555555555555555555555555',
      asset: 'USDC',
      network: 'base',
      steps: ['Open Whop payout settings', 'Add this wallet as the crypto payout method'],
      warnings: ['Double-check the network before saving.'],
    },
  },
  '/api/projects/p1/whop/sessions': { sessions: [] },
  '/api/projects/p1/whop/ledger': { events: [] },
  '/api/projects/p1/whop/payout-receipts': { receipts: [] },
  '/api/shopify/status': { configured: true, shops: [] },
  '/api/smart-bridge/policy': { maxSpreadBps: 50, maxQuoteWindowSecs: 60 },
  '/api/remote-patches': {
    patches: [],
    currentVersion: '1.0.0',
    currentChecksum: 'abc123',
    killSwitchEngaged: false,
  },
  '/api/wallet-registry/audit': {
    audit: [
      {
        seq: 1,
        actor: 'operator@sweeproute.test',
        action: 'wallet.register',
        walletId: 'op-main-base',
        at: 1767000000,
        detail: 'registered stablecoin wallet on base',
      },
    ],
  },
  // Channels fixtures (story N7): the Gmail connection shapes
  // gmail_rails.rs serves (health fields only, no token
  // material) and the outbox viewer's delivery-state rows (no
  // params field exists in the served shape).
  '/api/fiat/gmail/connection': {
    connection: {
      id: 'gmail-op',
      projectId: null,
      accountScope: 'operator',
      emailAddress: 'operator-alerts@example.test',
      status: 'connected',
      connected: true,
      allowlist: [{ sender: 'alerts@bank.example', dkimDomain: 'bank.example' }],
      tokenExpiresAt: 1767225600,
      lastPolledAt: '2026-12-31 09:55:00 UTC',
      lastError: null,
      createdAt: '2026-12-30 08:00:00 UTC',
    },
  },
  '/api/fiat/gmail/connections': {
    connections: [
      {
        id: 'gmail-op',
        projectId: null,
        accountScope: 'operator',
        emailAddress: 'operator-alerts@example.test',
        status: 'connected',
        connected: true,
        allowlist: [{ sender: 'alerts@bank.example', dkimDomain: 'bank.example' }],
        tokenExpiresAt: 1767225600,
        lastPolledAt: '2026-12-31 09:55:00 UTC',
        lastError: null,
        createdAt: '2026-12-30 08:00:00 UTC',
      },
      {
        id: 'gmail-merchant',
        projectId: 'p1',
        accountScope: 'merchant',
        emailAddress: 'merchant-alerts@example.test',
        status: 'connected',
        connected: true,
        allowlist: [],
        tokenExpiresAt: 1767225600,
        lastPolledAt: null,
        lastError: null,
        createdAt: '2026-12-30 09:00:00 UTC',
      },
    ],
  },
  '/api/projects/p1/fiat/gmail/connection': {
    connection: {
      id: 'gmail-merchant',
      projectId: 'p1',
      accountScope: 'merchant',
      emailAddress: 'merchant-alerts@example.test',
      status: 'connected',
      connected: true,
      allowlist: [],
      tokenExpiresAt: 1767225600,
      lastPolledAt: null,
      lastError: null,
      createdAt: '2026-12-30 09:00:00 UTC',
    },
  },
  '/api/email/outbox': {
    emails: [
      {
        id: 'mail-1',
        template: 'password_reset',
        recipient: 'merchant@example.test',
        status: 'pending',
        attempts: 2,
        lastError: 'provider_unreachable',
        createdAt: '2026-12-31 10:00:00 UTC',
        sentAt: null,
      },
      {
        id: 'mail-2',
        template: 'payment_received',
        recipient: 'operator@example.test',
        status: 'sent',
        attempts: 1,
        lastError: null,
        createdAt: '2026-12-31 09:00:00 UTC',
        sentAt: '2026-12-31 09:00:05 UTC',
      },
    ],
  },
  // Risk and operations fixtures (story N8): the real API
  // shapes for the blacklist status, the analytics funnel, the
  // operator off-ramp jobs list and one job's detail read.
  '/api/blacklist/status': {
    states: [
      {
        chainId: 84532,
        tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
        address: '0x9999999999999999999999999999999999999999',
        targetKind: 'platform',
        tenantId: null,
        projectId: null,
        blacklisted: true,
        firstDetectedBlock: 100,
        firstDetectedTx: '0xabc',
        lastCheckedBlock: 120,
      },
    ],
    pauses: [
      {
        chainId: 84532,
        scopeKind: 'platform',
        scopeId: '00000000-0000-0000-0000-000000000000',
        source: 'operator',
        reason: 'manual review',
      },
    ],
  },
  '/api/analytics/funnel': {
    funnel: [
      {
        projectId: 'p1',
        projectName: 'Acme Store',
        chainId: 84532,
        tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
        tokenSymbol: 'USDC',
        funnel: {
          totalCreated: 10,
          totalPaid: 8,
          totalSwept: 7,
          createdToPaidRate: 0.8,
          paidToSweptRate: 0.875,
          overallConversionRate: 0.7,
          periodStart: '2026-12-02T00:00:00Z',
          periodEnd: '2027-01-01T00:00:00Z',
        },
      },
    ],
    periodStart: '2026-12-02T00:00:00Z',
    periodEnd: '2027-01-01T00:00:00Z',
    days: 30,
  },
  '/api/offramp/jobs': {
    jobs: [
      {
        id: 'job-1',
        projectId: 'p1',
        walletEntryId: 'w1',
        walletAddress: '0x7777777777777777777777777777777777777777',
        chainId: 84532,
        asset: 'USDC',
        network: 'base',
        decimals: 6,
        amountMinor: 10000000,
        fiatCurrency: 'AED',
        stage: 'completed',
        failedStage: null,
        failureReason: null,
        depositAddress: '0x8888888888888888888888888888888888888888',
        depositMemo: null,
        estimateRate: null,
        estimateFiatMinor: null,
        estimateFeeMinor: null,
        transferTxHash: null,
        exchangeDepositId: null,
        creditedAmountMinor: null,
        sellOrderId: null,
        grossFiatMinor: null,
        tradingFeeFiatMinor: null,
        netFiatMinor: null,
        withdrawalId: null,
        withdrawalFeeFiatMinor: null,
        finalFiatMinor: null,
        createdAt: 1767000000,
        updatedAt: 1767000100,
      },
    ],
  },
  '/api/projects/p1/offramp/jobs/job-1': {
    job: {
      id: 'job-1',
      projectId: 'p1',
      walletEntryId: 'w1',
      walletAddress: '0x7777777777777777777777777777777777777777',
      chainId: 84532,
      asset: 'USDC',
      network: 'base',
      decimals: 6,
      amountMinor: 10000000,
      fiatCurrency: 'AED',
      stage: 'completed',
      failedStage: null,
      failureReason: null,
      depositAddress: '0x8888888888888888888888888888888888888888',
      depositMemo: null,
      estimateRate: null,
      estimateFiatMinor: null,
      estimateFeeMinor: null,
      transferTxHash: null,
      exchangeDepositId: null,
      creditedAmountMinor: null,
      sellOrderId: null,
      grossFiatMinor: null,
      tradingFeeFiatMinor: null,
      netFiatMinor: null,
      withdrawalId: null,
      withdrawalFeeFiatMinor: null,
      finalFiatMinor: null,
      createdAt: 1767000000,
      updatedAt: 1767000100,
    },
  },
  // The boot probe for the signed-in cells: a live session, so the
  // shell renders. The Login and Setup pages override this per page
  // (see their `routes` below) with signed-out shapes.
  '/api/auth/setup-status': {
    initialized: true,
    requiresSetupToken: false,
    user: { id: 'u1', email: 'operator@sweeproute.test', role: 'operator_admin', totpEnabled: false },
    canRefresh: false,
  },
};

const server = createServer(async (req, res) => {
  const path = new URL(req.url, 'http://localhost').pathname;
  if (FIXTURES[path]) {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify(FIXTURES[path]));
    return;
  }
  if (path.startsWith('/api/')) {
    res.writeHead(404, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: 'route not found' }));
    return;
  }
  const filePath = normalize(join(DIST, path === '/' ? 'index.html' : path));
  try {
    const data = await readFile(filePath);
    res.writeHead(200, { 'Content-Type': MIME[extname(filePath)] ?? 'application/octet-stream' });
    res.end(data);
  } catch {
    const data = await readFile(join(DIST, 'index.html'));
    res.writeHead(200, { 'Content-Type': MIME['.html'] });
    res.end(data);
  }
});

await new Promise((resolve) => server.listen(0, resolve));
const base = 'http://localhost:' + server.address().port;

// Cloud edition fixture server (stories C1, C3 and C6): serves the built cloud
// edition (web/dist-cloud) at the Worker's /admin mount (see the
// server below; defect C-1), plus fixture
// answers for the deployed cloud Worker's admin routes in the
// shapes admin.rs and admin_control.rs return. The cloud admin token is proven
// against GET /admin/credential-health (the cloud login's own
// check); the region-switches read answers for the proof operator
// with upi decided on and sepa decided off — every other region is
// undecided, which the screen must show as its own state.
const CLOUD_DIST = join(root, 'web', 'dist-cloud');
const CLOUD_FIXTURES = {
  '/admin/operators': {
    operators: [
      {
        id: '0x1111111111111111111111111111111111111111',
        name: 'Proof Operator',
        operatorCollector: '0x1111111111111111111111111111111111111111',
        status: 'active',
        policyEpoch: 4,
        createdAt: '2026-12-31T12:00:00.000Z',
      },
    ],
    nextCursor: null,
  },
  // The deployed cloud Worker's credential-health shape (story C6):
  // the latest report per operator and secret name, fingerprints
  // and metadata only. The fingerprint below is a fixture string;
  // the Secret status screen must never render it.
  '/admin/credential-health': {
    credentialHealth: [
      {
        operatorId: 'op-proof',
        operatorName: 'Proof Operator',
        name: 'API_AUTH_TOKEN',
        fingerprint: 'a94a8fe5ccb19ba61c4c0873d391e987982fbbd3d8e2f1c4e5a6b7c8d9e0f1a2',
        status: 'ok',
        expiresAt: null,
        reportedAt: 1767000000,
      },
      {
        operatorId: 'op-proof',
        operatorName: 'Proof Operator',
        name: 'RELAYER_AUTH_TOKEN',
        fingerprint: 'b94a8fe5ccb19ba61c4c0873d391e987982fbbd3d8e2f1c4e5a6b7c8d9e0f1a2',
        status: 'expiring',
        expiresAt: 1769600000,
        reportedAt: 1767000000,
      },
    ],
  },
  // The deployed Worker's list_audit_log shape (story C5):
  // { auditLogs, nextCursor }, newest first.
  '/admin/audit-log': {
    auditLogs: [
      {
        id: 42,
        chainId: 84532,
        operatorCollector: '0x1111111111111111111111111111111111111111',
        recipient: '0x2222222222222222222222222222222222222222',
        oldFlatUsdMicros: 500000,
        newFlatUsdMicros: 1000000,
        oldPlatformBps: 100,
        newPlatformBps: 120,
        oldOperatorBps: null,
        newOperatorBps: 200,
        actor: 'proof-admin',
        reason: 'Weekly review',
        createdAt: '2026-12-30T10:00:00Z',
      },
    ],
    nextCursor: '42',
  },
  '/admin/region-switches': {
    operatorId: 'op-proof',
    switches: [
      { region: 'upi', enabled: true },
      { region: 'sepa', enabled: false },
    ],
    effectiveOn: 'next_signed_config',
  },
  // The deployed Worker's key list shape (story C2, d1_store
  // KeyListItem): metadata only — no hash, no secret on the read.
  '/admin/operators/keys': {
    keys: [
      { id: 'proof-node-key', operatorId: 'op-proof', operatorName: 'Proof Operator', scopes: ['config-read'], revoked: 0 },
      {
        id: 'proof-old-key',
        operatorId: 'op-proof',
        operatorName: 'Proof Operator',
        scopes: ['config-read', 'heartbeat-write'],
        revoked: 1,
      },
    ],
  },
};

// The cloud fixture server mirrors the deployed Worker's mount
// (defect C-1): the console shell is served under /admin — /admin
// and /admin/ return the shell, /admin/<page> browser navigations
// (Accept: text/html) fall back to the shell, the bundle files are
// served at /assets/*, and the exact API fixture paths answer JSON.
// Anything else under /admin/ or /operator/ is the API namespace
// and answers 404 JSON, as a non-navigation request to the Worker
// does. Serving the cloud build at the origin root instead hid
// C-1: the router's missing /admin basename only shows at the
// real mount.
async function serveCloudShell(res) {
  const data = await readFile(join(CLOUD_DIST, 'index.html'));
  res.writeHead(200, { 'Content-Type': MIME['.html'] });
  res.end(data);
}

const cloudServer = createServer(async (req, res) => {
  const path = new URL(req.url, 'http://localhost').pathname;
  // The Worker's try_serve_ui runs before its API routes: a
  // browser navigation (Accept: text/html) to ANY /admin path —
  // including paths that are also API routes, like /admin/operators
  // (diagnosis D3) — gets the shell, and only API-shaped requests
  // reach the routes. The fixture answers below are the API side
  // of that split.
  const isNavigation =
    req.method === 'GET' && (req.headers.accept ?? '').includes('text/html');
  if (isNavigation && (path === '/admin' || path.startsWith('/admin/'))) {
    await serveCloudShell(res);
    return;
  }
  if (CLOUD_FIXTURES[path]) {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify(CLOUD_FIXTURES[path]));
    return;
  }
  if (path.startsWith('/assets/')) {
    const filePath = normalize(join(CLOUD_DIST, path));
    try {
      const data = await readFile(filePath);
      res.writeHead(200, { 'Content-Type': MIME[extname(filePath)] ?? 'application/octet-stream' });
      res.end(data);
    } catch {
      res.writeHead(404, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: 'route not found' }));
    }
    return;
  }
  if (path.startsWith('/admin/') || path.startsWith('/operator/')) {
    // SPA fallback, mirroring admin.rs try_serve_ui: a browser
    // navigation to a page path gets the shell; an API-shaped
    // request (no text/html Accept) gets the JSON error.
    if (req.method === 'GET' && (req.headers.accept ?? '').includes('text/html')) {
      await serveCloudShell(res);
      return;
    }
    res.writeHead(404, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: 'route not found' }));
    return;
  }
  res.writeHead(404, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify({ error: 'route not found' }));
});

await new Promise((resolve) => cloudServer.listen(0, resolve));
const cloudBase = 'http://localhost:' + cloudServer.address().port;

const CELLS = [
  { name: 'desktop-light', viewport: { width: 1280, height: 800 }, theme: 'light' },
  { name: 'desktop-dark', viewport: { width: 1280, height: 800 }, theme: 'dark' },
  { name: 'mobile-light', viewport: { width: 390, height: 844 }, theme: 'light' },
  { name: 'mobile-dark', viewport: { width: 390, height: 844 }, theme: 'dark' },
];
const PROOF_USER = { id: 'u1', email: 'operator@sweeproute.test', role: 'operator_admin', totpEnabled: false };

function fulfillJson(route, status, body) {
  return route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
}

const PAGES = [
  { name: 'overview', path: '/', waitFor: 'Get set up' },
  { name: 'catalogue', path: '/catalogue', waitFor: 'Component catalogue' },
  {
    // Login (F1): signed-out boot probe, initialized node. The flow
    // proves the retired behaviour end to end: a 401 answers with the
    // one plain-English line; a good sign-in lands on Overview.
    name: 'login',
    path: '/login',
    waitFor: 'Sign in securely',
    routes: async (page, state) => {
      await page.route('**/api/auth/setup-status', (route) =>
        fulfillJson(route, 200, {
          initialized: true,
          requiresSetupToken: false,
          user: state.authed ? PROOF_USER : null,
          canRefresh: false,
        }),
      );
      await page.route('**/api/auth/login', (route) => {
        const body = route.request().postDataJSON() ?? {};
        if (body.password === 'wrong-password') {
          return fulfillJson(route, 401, { error: 'invalid credentials' });
        }
        state.authed = true;
        return fulfillJson(route, 200, { user: PROOF_USER });
      });
    },
    flow: async (page) => {
      await page.getByLabel('Email').fill('operator@sweeproute.test');
      await page.getByLabel('Password').fill('wrong-password');
      await page.getByRole('button', { name: 'Sign in securely' }).click();
      await page.waitForSelector('text=Email, password or two-factor code is wrong. Check them and try again.', {
        timeout: 15000,
      });
      await page.getByLabel('Password').fill('a-long-password');
      await page.getByRole('button', { name: 'Sign in securely' }).click();
      await page.waitForSelector('text=Get set up', { timeout: 15000 });
    },
  },
  {
    // Setup (F1): signed-out boot probe, fresh node. The flow fills
    // the first-run form and a completed setup lands on Overview.
    name: 'setup',
    path: '/setup',
    waitFor: 'Create account',
    routes: async (page, state) => {
      await page.route('**/api/auth/setup-status', (route) =>
        fulfillJson(route, 200, {
          initialized: state.authed,
          requiresSetupToken: true,
          user: state.authed ? PROOF_USER : null,
          canRefresh: false,
        }),
      );
      await page.route('**/api/auth/setup', (route) => {
        state.authed = true;
        return fulfillJson(route, 201, {
          tenant: { name: 'Acme Payments', mode: 'hybrid', operatorCollector: '' },
        });
      });
    },
    flow: async (page) => {
      await page.getByLabel('Setup token from the server').fill('proof-token');
      await page.getByLabel('Business name').fill('Acme Payments');
      await page.getByLabel('Email').fill('operator@sweeproute.test');
      await page.getByLabel('Password, at least 12 characters').fill('a-long-password');
      await page.getByRole('button', { name: 'Create account' }).click();
      await page.waitForSelector('text=Get set up', { timeout: 15000 });
    },
  },
  {
    // Forgot password (U1): request + complete on the one session
    // system. A wrong code answers with the server's refusal line;
    // the right code completes and the done message points back to
    // sign-in. The fixture code is a test-only value.
    name: 'forgot-password',
    path: '/forgot-password',
    waitFor: 'Send reset code',
    routes: async (page) => {
      await page.route('**/api/auth/password-reset/request', (route) =>
        fulfillJson(route, 200, {
          ok: true,
          message: 'If that email has an account, a reset code is on its way. It works for 60 minutes.',
        }),
      );
      await page.route('**/api/auth/password-reset/complete', (route) => {
        const body = route.request().postDataJSON() ?? {};
        if (body.token !== 'proof-reset-code') {
          return fulfillJson(route, 401, {
            error: 'that reset code is wrong, already used, or expired. Request a new one.',
          });
        }
        return fulfillJson(route, 200, {
          ok: true,
          message: 'Password reset. Every session ended. Sign in with the new password.',
        });
      });
    },
    flow: async (page) => {
      await page.getByLabel('Email', { exact: true }).fill('operator@sweeproute.test');
      await page.getByRole('button', { name: 'Send reset code' }).click();
      await page.waitForSelector('text=If that email has an account, a reset code is on its way.', {
        timeout: 15000,
      });
      await page.getByLabel('Reset code from the email').fill('wrong-code');
      await page.getByLabel('New password, at least 12 characters').fill('a-new-password-1');
      await page.getByLabel('Type the new password again').fill('a-new-password-1');
      await page.getByRole('button', { name: 'Set the new password' }).click();
      await page.waitForSelector('text=that reset code is wrong, already used, or expired.', {
        timeout: 15000,
      });
      await page.getByLabel('Reset code from the email').fill('proof-reset-code');
      await page.getByRole('button', { name: 'Set the new password' }).click();
      await page.waitForSelector('text=Password reset. Every session ended.', { timeout: 15000 });
    },
  },
  // Money Core pages (packet F2): the signed-in boot fixture from
  // FIXTURES applies; each page reads its own fixture route above.
  {
    // Invoices (F2, re-proved by story N1): the page's one action
    // is the Create invoice button; the flow clicks it and the
    // Create invoice form must land.
    name: 'invoices',
    path: '/invoices',
    waitFor: 'Order inv-1001',
    search: true,
    flow: async (page) => {
      await page.getByRole('button', { name: 'Create invoice' }).click();
      await page.waitForSelector('text=Create invoice and QR code', { timeout: 15000 });
    },
  },
  {
    // Create invoice (F2): the flow fills the form; the create POST
    // is intercepted with a created payment, and the success block
    // (deposit address + checkout link) must appear.
    name: 'create-invoice',
    path: '/create-invoice',
    waitFor: 'Create invoice and QR code',
    routes: async (page) => {
      await page.route('**/api/payments', (route) => {
        if (route.request().method() !== 'POST') return route.continue();
        return fulfillJson(route, 201, {
          payment: {
            id: 'pay-9',
            projectId: 'p1',
            status: 'pending',
            expectedAmount: '10000000',
            receivedAmount: '0',
            depositAddress: '0x3333333333333333333333333333333333333333',
            netAmount: '8700000',
            operatorFee: '200000',
            platformFee: '1100000',
            tokenDecimals: 6,
            tokenSymbol: 'USDC',
            orderId: 'inv-2002',
            chainId: 84532,
          },
          checkoutUrl: '/#checkout/pay-9',
        });
      });
    },
    flow: async (page) => {
      await page.getByLabel('Order number').fill('inv-2002');
      await page.getByLabel('Amount in US dollars').fill('10.00');
      await page.getByRole('button', { name: 'Create invoice and QR code' }).click();
      await page.waitForSelector(
        'text=Invoice created. Deposit address: 0x3333333333333333333333333333333333333333',
        { timeout: 15000 },
      );
    },
  },
  {
    name: 'transactions',
    path: '/transactions',
    waitFor: 'Paid totals: merchant 8.70, operator 0.20, platform 1.10 USDC.',
    search: true,
  },
  {
    // Sweeps (F2): the flow submits the trigger form; the trigger
    // POST is intercepted as queued, and the status line must say so.
    name: 'sweeps',
    path: '/sweeps',
    waitFor: 'Batch 12345678 on Base Sepolia testnet',
    routes: async (page) => {
      await page.route('**/api/sweeps/trigger', (route) =>
        fulfillJson(route, 200, { queued: true, batch: null }),
      );
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Queue sweep batch' }).click();
      await page.waitForSelector(
        'text=Sweep batch queued. Sign and send it from your wallet, then mark it submitted.',
        { timeout: 15000 },
      );
    },
  },
  {
    name: 'watcher',
    path: '/watcher',
    waitFor: 'Last block seen 12345. Needs 3 confirmation(s). Chain identity checked.',
  },
  {
    // Escrow (F2, re-proved by story N1): the claim flow runs
    // against an injected fake browser wallet for the fixture's
    // beneficiary (the wallet-balance flow's pattern): the fake
    // answers the claim module's calls in the component test's
    // shapes, and the confirmed line must appear. No real wallet
    // or chain is involved.
    name: 'escrow',
    path: '/escrow',
    waitFor: 'Escrowed: 5.00 USDC (5000000 smallest units)',
    routes: async (page) => {
      await page.addInitScript(() => {
        window.ethereum = {
          request: async ({ method, params }) => {
            if (method === 'eth_requestAccounts') return ['0x1111111111111111111111111111111111111111'];
            if (method === 'wallet_switchEthereumChain') return null;
            if (method === 'eth_chainId') return '0x14a34';
            if (method === 'eth_call') {
              const data = params[0].data;
              if (data.startsWith('0x6d5ddf71')) return '0x' + '4c4b40'.padStart(64, '0');
              return '0x';
            }
            if (method === 'eth_sendTransaction') return '0xproofclaim';
            if (method === 'eth_getTransactionReceipt') return { status: '0x1' };
            throw new Error('unexpected ' + method);
          },
        };
      });
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Claim escrowed funds' }).click();
      await page.waitForSelector('text=Claim confirmed. Tx: 0xproofclaim', { timeout: 15000 });
    },
  },
  // Merchants and Projects pages (packet F3): the signed-in boot
  // fixture applies; the merchants and add-merchant and
  // sweep-settings desktop-light cells run their action flows
  // against intercepted answers.
  {
    name: 'merchants',
    path: '/merchants',
    waitFor: 'Operator commission so far: 0.20.',
    search: true,
    routes: async (page) => {
      await page.route('**/api/projects/p1/disable', (route) =>
        fulfillJson(route, 200, {
          project: { id: 'p1' },
          openDeposits: 1,
          paidDeposits: 1,
          message:
            'Merchant removed. New invoices are stopped and the API key no longer creates invoices. Nothing was deleted: 1 open invoice(s) keep their record and 1 paid deposit(s) still sweep to the merchant wallet.',
        }),
      );
      await page.route('**/api/projects/p2/enable', (route) =>
        fulfillJson(route, 200, {
          project: { id: 'p2' },
          openDeposits: 0,
          paidDeposits: 0,
          message: 'Merchant is active again. New invoices are allowed.',
        }),
      );
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Make active again' }).click();
      await page.waitForSelector('text=Merchant is active again. New invoices are allowed.', {
        timeout: 15000,
      });
      await page.getByRole('button', { name: 'Remove merchant' }).first().click();
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('button', { name: 'Remove merchant' }).click();
      await page.waitForSelector('text=Merchant removed. New invoices are stopped', { timeout: 15000 });
    },
  },
  {
    // Add merchant (MT-3 -> POST /api/merchants): the flow fills the
    // merchant provisioning form; POST /api/merchants is intercepted
    // with the provisioned tenant, owner, project, and one-time API key.
    name: 'add-merchant',
    path: '/add-merchant',
    waitFor: 'The merchant keeps their own wallet. You never hold their money.',
    routes: async (page) => {
      await page.route('**/api/rbac/me', (route) =>
        fulfillJson(route, 200, {
          role: 'operator_admin',
          permissions: [
            { resource: 'merchant', action: 'create' },
            { resource: 'project', action: 'create' },
            { resource: 'project', action: 'read' },
          ],
        }),
      );
      await page.route('**/api/merchants', (route) => {
        if (route.request().method() !== 'POST') return route.continue();
        return fulfillJson(route, 201, {
          tenant: { id: 't9', name: 'Acme Corp', mode: 'merchant' },
          owner: { id: 'u9', email: 'owner@acme.example', role: 'root' },
          project: { id: 'p9', name: 'Acme Store' },
          apiKey: 'sr_live_proofkey',
          message: 'Merchant provisioned. Save the API key now; it is shown once.',
        });
      });
    },
    flow: async (page) => {
      await page.getByLabel('Merchant name').fill('Acme Corp');
      await page.getByLabel('Owner email').fill('owner@acme.example');
      await page.getByLabel('First project name').fill('Acme Store');
      await page.getByLabel('Merchant wallet address').fill('0x6666666666666666666666666666666666666666');
      await page.getByRole('button', { name: 'Add merchant' }).click();
      await page.waitForSelector('text=API key: sr_live_proofkey', { timeout: 15000 });
      await page.waitForSelector('text=Merchant provisioned. Save the API key now; it is shown once.', {
        timeout: 15000,
      });
    },
  },
  {
    // Create project (F3 form, story N3 flow): the flow fills the
    // shared form under its Create project wording; the create POST
    // is intercepted with the one-time secrets, and the shown-once
    // block must appear, exactly as the Add merchant flow proves
    // the same form under its own wording.
    name: 'create-project',
    path: '/create-project',
    waitFor: 'Fee status is shown on the merchant list before you rely on it.',
    routes: async (page) => {
      await page.route('**/api/rbac/me', (route) =>
        fulfillJson(route, 200, {
          role: 'operator_admin',
          permissions: [
            { resource: 'merchant', action: 'create' },
            { resource: 'project', action: 'create' },
            { resource: 'project', action: 'read' },
          ],
        }),
      );
      await page.route('**/api/projects', (route) => {
        if (route.request().method() !== 'POST') return route.continue();
        return fulfillJson(route, 201, {
          project: { id: 'p9', name: 'New Store' },
          apiKey: 'sr_live_proofkey',
          webhookSecret: 'whsec_proofsecret',
        });
      });
    },
    flow: async (page) => {
      await page.getByLabel('Merchant or project name').fill('New Store');
      await page.getByLabel('Merchant wallet address').fill('0x6666666666666666666666666666666666666666');
      await page.getByRole('button', { name: 'Create project' }).click();
      await page.waitForSelector('text=API key: sr_live_proofkey', { timeout: 15000 });
      await page.waitForSelector('text=Webhook secret: whsec_proofsecret', { timeout: 15000 });
    },
  },
  {
    // Projects (F3, story N3 flow): the flow opens the first row's
    // detail through the page's own View project button; the
    // single-project read is intercepted in the record's real
    // shape, and the detail screen must land.
    name: 'projects',
    path: '/projects',
    waitFor: 'Wallet 0x4444444444444444444444444444444444444444. Webhook: https://merchant.example/webhook.',
    search: true,
    routes: async (page) => {
      await page.route('**/api/projects/p1', (route) => {
        if (route.request().method() !== 'GET') return route.continue();
        return fulfillJson(route, 200, {
          project: {
            id: 'p1',
            name: 'Acme Store',
            recipientAddress: '0x4444444444444444444444444444444444444444',
            feePayerMode: 'merchant_absorbs',
            webhookUrl: 'https://merchant.example/webhook',
            operatorFeeBps: 200,
            disabledAt: null,
            createdAt: '2026-12-01T10:30:00Z',
          },
        });
      });
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'View project' }).first().click();
      await page.waitForSelector('text=The wallet, webhook, fee and status this project was created with.', {
        timeout: 15000,
      });
    },
  },
  {
    // Project detail (story N3): the single-project read the F3
    // packets left unbound, proven in four cells against the
    // intercepted detail answer above in the record's real shape.
    name: 'project-detail',
    path: '/projects/p1',
    waitFor: 'The wallet, webhook, fee and status this project was created with.',
    routes: async (page) => {
      await page.route('**/api/projects/p1', (route) => {
        if (route.request().method() !== 'GET') return route.continue();
        return fulfillJson(route, 200, {
          project: {
            id: 'p1',
            name: 'Acme Store',
            recipientAddress: '0x4444444444444444444444444444444444444444',
            feePayerMode: 'merchant_absorbs',
            webhookUrl: 'https://merchant.example/webhook',
            operatorFeeBps: 200,
            disabledAt: null,
            createdAt: '2026-12-01T10:30:00Z',
          },
        });
      });
    },
  },
  {
    // Sweep settings (F3): the flow saves the form; the PUT is
    // intercepted, and the saved line must appear.
    name: 'sweep-settings',
    path: '/sweep-settings',
    waitFor: 'Smallest sweep 5.00 USDC. Longest wait 6 hour(s). Fee status live.',
    routes: async (page) => {
      await page.route('**/api/projects/p1/sweep-settings', (route) => {
        if (route.request().method() !== 'PUT') return route.continue();
        return fulfillJson(route, 200, { setting: { id: 's1' } });
      });
    },
    flow: async (page) => {
      await page.getByLabel('Smallest sweep amount in US dollars').fill('5.50');
      await page.getByRole('button', { name: 'Save sweep settings' }).click();
      await page.waitForSelector('text=Sweep settings saved.', { timeout: 15000 });
    },
  },
  // Overview remainders, Connect and Admin pages (packet F4): the
  // signed-in boot fixture applies; the cloud, api-keys, webhooks,
  // deliveries, users, security and settings desktop-light cells
  // run their action flows against intercepted answers. Synthetic
  // one-time secrets in the flow answers are assembled from
  // fragments so no full key-shaped literal sits in this file (the
  // repository secret scan flags those even when fake).
  { name: 'health', path: '/node-health', waitFor: 'Base Sepolia testnet, BNB Smart Chain testnet' },
  { name: 'alerts', path: '/alerts', waitFor: 'The newest backup is too old.' },
  { name: 'backup', path: '/backup', waitFor: 'Newest backup is 2 hour(s) old.' },
  {
    // Cloud link (F4): the flow vetoes the announced change; the
    // veto POST is intercepted and the retired answer must appear.
    name: 'cloud',
    path: '/cloud',
    waitFor: 'collector change announced',
    routes: async (page) => {
      await page.route('**/api/platform-collector/veto', (route) =>
        fulfillJson(route, 200, { vetoed: true, chainId: 84532, epoch: 3 }),
      );
    },
    flow: async (page) => {
      await page.getByLabel('Network number').fill('84532');
      await page.getByLabel('Change number (epoch)').fill('3');
      await page.getByRole('button', { name: 'Veto this change' }).click();
      await page.waitForSelector('text=Change vetoed. The old fee wallet stays in place.', {
        timeout: 15000,
      });
    },
  },
  {
    // API keys (F4): the flow confirms the rotation in the dialog;
    // the rotate POST is intercepted with the one-time key, and the
    // shown-once block must appear in the row.
    name: 'api-keys',
    path: '/api-keys',
    waitFor: 'Key is active. The key itself is never shown again',
    routes: async (page) => {
      await page.route('**/api/projects/p1/api-key/rotate', (route) =>
        fulfillJson(route, 200, {
          apiKey: 'sr_live_' + 'proofkey',
          message: 'New API key created. Save it now; it is shown once. The old key no longer works.',
        }),
      );
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Rotate API key' }).first().click();
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('button', { name: 'Rotate API key' }).click();
      await page.waitForSelector('text=Save this new key now. It is shown once only.', {
        timeout: 15000,
      });
      await page.waitForSelector('text=' + 'sr_live_' + 'proofkey', { timeout: 15000 });
    },
  },
  {
    // Webhooks (F4): the flow saves a typed address; the PUT is
    // intercepted and the saved line must name the project.
    name: 'webhooks',
    path: '/webhooks',
    waitFor: 'Sending to https://merchant.example/webhook',
    search: true,
    routes: async (page) => {
      await page.route('**/api/projects/p1/webhook', (route) => {
        if (route.request().method() !== 'PUT') return route.continue();
        return fulfillJson(route, 200, {
          project: {
            id: 'p1',
            name: 'Acme Store',
            recipientAddress: '0x4444444444444444444444444444444444444444',
            feePayerMode: 'merchant_absorbs',
            webhookUrl: 'https://example.com/webhooks/sweeproute',
            operatorFeeBps: 200,
            disabledAt: null,
          },
        });
      });
    },
    flow: async (page) => {
      await page.getByLabel('Webhook address').fill('https://example.com/webhooks/sweeproute');
      await page.getByRole('button', { name: 'Save webhook address' }).click();
      await page.waitForSelector('text=Webhook saved for Acme Store.', { timeout: 15000 });
    },
  },
  {
    // Deliveries (F4): the flow retries the failed delivery; the
    // retry POST flips the intercepted list answer to delivered,
    // and the re-read row must show the new tries line.
    name: 'deliveries',
    path: '/deliveries',
    waitFor: 'Tries: 3. Last reply code 500. Last problem: connection refused',
    search: true,
    routes: async (page, state) => {
      await page.route('**/api/webhooks/deliveries/d1/retry', (route) => {
        state.retried = true;
        return fulfillJson(route, 200, {});
      });
      await page.route('**/api/webhooks/deliveries', (route) => {
        if (route.request().method() !== 'GET') return route.continue();
        const first = state.retried
          ? {
              id: 'd1',
              projectId: 'p1',
              eventType: 'payment_complete',
              attempts: 4,
              status: 'delivered',
              lastHttpStatus: 200,
              lastError: null,
            }
          : {
              id: 'd1',
              projectId: 'p1',
              eventType: 'payment_complete',
              attempts: 3,
              status: 'failed',
              lastHttpStatus: 500,
              lastError: 'connection refused',
            };
        return fulfillJson(route, 200, {
          deliveries: [
            first,
            {
              id: 'd2',
              projectId: 'p1',
              eventType: 'payment_complete',
              attempts: 1,
              status: 'delivered',
              lastHttpStatus: 200,
              lastError: null,
            },
          ],
        });
      });
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Retry delivery' }).click();
      await page.waitForSelector('text=Tries: 4. Last reply code 200.', { timeout: 15000 });
    },
  },
  {
    // Users (F4): the flow invites a user; the POST is intercepted
    // (reads continue to the fixture) and the invited line appears.
    name: 'users',
    path: '/users',
    waitFor: 'Root owner. Two-factor is on.',
    routes: async (page) => {
      await page.route('**/api/users', (route) => {
        if (route.request().method() !== 'POST') return route.continue();
        return fulfillJson(route, 201, {});
      });
    },
    flow: async (page) => {
      await page.getByLabel('Email').fill('new@sweeproute.test');
      await page.getByLabel('First password, at least 12 characters').fill('a-long-password');
      await page.getByRole('button', { name: 'Invite user' }).click();
      await page.waitForSelector(
        'text=User invited. They can sign in now with the first password.',
        { timeout: 15000 },
      );
    },
  },
  {
    // Security (F4): the flow runs the two-factor setup; the setup
    // POST is intercepted with the one-time secret, the verify POST
    // answers empty, and the turned-on line must appear.
    name: 'security',
    path: '/security',
    waitFor: 'Two-factor is off. Turn it on below.',
    routes: async (page) => {
      await page.route('**/api/auth/totp/setup', (route) =>
        fulfillJson(route, 200, {
          base32Secret: 'JBSWY3DP' + 'EHPK3PXP',
          otpauthUri: 'otpauth://totp/proof',
          pending: true,
        }),
      );
      await page.route('**/api/auth/totp/verify', (route) => fulfillJson(route, 200, {}));
    },
    flow: async (page) => {
      const setupForm = page.locator('form', { has: page.locator('input[name="currentCode"]') });
      await setupForm.locator('input[name="password"]').fill('a-long-password');
      await setupForm.getByRole('button', { name: 'Set up two-factor' }).click();
      await page.waitForSelector('text=Save this secret in your authenticator app now.', {
        timeout: 15000,
      });
      await page.getByLabel('Six-digit code from your authenticator app').fill('123456');
      await page.getByRole('button', { name: 'Verify and turn on two-factor' }).click();
      await page.waitForSelector(
        'text=Two-factor is on. A fresh six-digit code is needed at every sign in.',
        { timeout: 15000 },
      );
    },
  },
  {
    // Settings (F4 + N9): the flow flips the theme through the
    // shared switch (the document theme must follow), saves a
    // central-configuration value through the config API (the PUT
    // is intercepted with the updated entry), then follows the
    // Cloud link shortcut to the cloud page.
    name: 'settings',
    path: '/settings',
    waitFor: 'Testnet. No real money moves on this dashboard.',
    routes: async (page) => {
      await page.route('**/api/settings/config/BACKUP_DIR', (route) => {
        if (route.request().method() !== 'PUT') return route.continue();
        return fulfillJson(route, 200, {
          key: 'BACKUP_DIR',
          group: 'backup',
          kind: 'string',
          secret: false,
          isSet: true,
          value: '/srv/backups',
          source: 'file',
          pendingValue: null,
          pendingSet: null,
          appliesAt: 'restart',
          writable: true,
          writeBlockedReason: null,
        });
      });
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Switch light or dark theme' }).click();
      await page.waitForFunction(
        () => document.documentElement.dataset.theme === 'dark',
        { timeout: 15000 },
      );
      await page.waitForSelector('text=Central configuration', { timeout: 15000 });
      await page.getByRole('button', { name: 'Edit' }).click();
      await page.getByLabel('New value: BACKUP_DIR').fill('/srv/backups');
      await page.getByRole('button', { name: 'Save' }).click();
      await page.waitForSelector('text=Saved. It takes effect when the node restarts.', {
        timeout: 15000,
      });
      await page.getByRole('button', { name: 'Cloud link' }).click();
      await page.waitForSelector('text=Cloud connected.', { timeout: 15000 });
    },
  },
  {
    // Wallet balance (F5): the flow converts by percent; the create
    // POST is intercepted with a created job and its server-built
    // transfer, the estimate note and the sign button must appear,
    // and the sign step — against an injected fake browser wallet —
    // records the transfer and lands on the Conversions page.
    name: 'wallet-balance',
    path: '/wallet-balance',
    waitFor: 'Available to convert: 25.50 USDC',
    routes: async (page) => {
      await page.addInitScript(() => {
        window.ethereum = {
          request: async ({ method }) => {
            if (method === 'eth_requestAccounts') return ['0x8888888888888888888888888888888888888888'];
            if (method === 'wallet_switchEthereumChain') return null;
            if (method === 'eth_sendTransaction') return '0xproofhash';
            throw new Error('unexpected ' + method);
          },
        };
      });
      await page.route('**/api/projects/p1/offramp/jobs', (route) => {
        if (route.request().method() !== 'POST') return route.continue();
        return fulfillJson(route, 201, {
          job: {
            id: 'j9',
            projectId: 'p1',
            walletEntryId: 'w1',
            walletAddress: '0x7777777777777777777777777777777777777777',
            chainId: 84532,
            asset: 'USDC',
            network: 'base',
            decimals: 6,
            amountMinor: 25500000,
            fiatCurrency: 'AED',
            stage: 'awaiting_transfer',
            failedStage: null,
            failureReason: null,
            depositAddress: '0x9999999999999999999999999999999999999999',
            depositMemo: null,
            estimateRate: null,
            estimateFiatMinor: 9300,
            estimateFeeMinor: 100,
            transferTxHash: null,
            exchangeDepositId: null,
            creditedAmountMinor: null,
            sellOrderId: null,
            grossFiatMinor: null,
            tradingFeeFiatMinor: null,
            netFiatMinor: null,
            withdrawalId: null,
            withdrawalFeeFiatMinor: null,
            finalFiatMinor: null,
            createdAt: 1767000000,
            updatedAt: 1767000000,
          },
          transfer: {
            walletAddress: '0x7777777777777777777777777777777777777777',
            tokenAddress: "0x036cbd53842c5426634e7929541ec2318f3dcf7e",
            to: '0x9999999999999999999999999999999999999999',
            amountMinor: 25500000,
            chainId: 84532,
            calldata: '0xproofcalldata',
          },
        });
      });
      await page.route('**/api/projects/p1/offramp/jobs/j9/transfer', (route) =>
        fulfillJson(route, 200, { job: { id: 'j9' } }),
      );
    },
    flow: async (page) => {
      await page.getByLabel('Percent of available balance').selectOption('100');
      await page.getByRole('button', { name: 'Convert to bank' }).click();
      await page.waitForSelector('text=Sign the transfer in your wallet', { timeout: 15000 });
      await page.getByRole('button', { name: 'Sign the transfer in your wallet' }).click();
      await page.waitForSelector('text=25.50 USDC → AED · Credited at your exchange', {
        timeout: 15000,
      });
    },
  },
  {
    // Conversions (F5): the fixture jobs render one running panel
    // (estimate note) and one completed panel (final note). N8
    // adds operator oversight and approval in this same off-ramp
    // surface, plus a project-scoped job detail read.
    name: 'conversions',
    path: '/conversions',
    waitFor: '25.50 USDC → AED · Credited at your exchange',
    routes: async (page) => {
      await page.route('**/api/rbac/me', (route) =>
        fulfillJson(route, 200, {
          role: 'operator_admin',
          permissions: [
            { resource: 'fiat', action: 'read' },
            { resource: 'fiat', action: 'update' },
            { resource: 'project', action: 'read' },
          ],
        }),
      );
      await page.route('**/api/offramp/connections/c1/approve-change', (route) =>
        fulfillJson(route, 200, { connection: { id: 'c1', status: 'active' } }),
      );
    },
    flow: async (page) => {
      const offramp = page.locator('section', {
        has: page.getByRole('heading', { name: 'Off-ramp oversight (operator)' }),
      });
      await page.waitForSelector('text=USDC to AED · completed', { timeout: 15000 });
      await offramp.getByLabel('Connection identifier').fill('c1');
      await offramp.getByRole('button', { name: 'Approve connection change' }).click();
      await page.waitForSelector('text=Connection c1 is now active.', { timeout: 15000 });
      await offramp.getByLabel('Job identifier').fill('job-1');
      await offramp.getByRole('button', { name: 'Read job' }).click();
      await page.waitForSelector('text=Stage: completed', { timeout: 15000 });
    },
  },
  {
    // Wallet registry (story N4): the registry's twelve routes as
    // one screen. The flow opens the operator wallet's detail
    // through its View wallet button (the single-wallet read is
    // intercepted in the record's real shape) and then registers a
    // new operator wallet against an intercepted create answer.
    name: 'wallet-registry',
    path: '/wallet-registry',
    waitFor: 'Fee-pull allowance: 8988000 remaining of 10000000 approved (minor units)',
    routes: async (page) => {
      await page.route('**/api/wallet-registry/wallets/op-main-base', (route) =>
        fulfillJson(route, 200, {
          id: 'op-main-base',
          scope: { scope: 'operator' },
          kind: { kind: 'stablecoin', chain: 'base' },
          identifier: '0x1111111111111111111111111111111111111111',
          currency: 'USDC',
          status: 'active',
          verification: { evidence: 'attestation', by: 'operator', at: 1767000000 },
          limitMinor: null,
          allowanceCapMinor: 10000000,
          allowanceRemainingMinor: 8988000,
          allowanceReportingEnabled: false,
          policyEpoch: 0,
          verificationLabel: 'attested',
          statusName: 'active',
        }),
      );
      await page.route('**/api/wallet-registry/wallets', (route) => {
        if (route.request().method() !== 'POST') return route.continue();
        return fulfillJson(route, 201, {
          id: 'op-rail-upi',
          scope: { scope: 'operator' },
          kind: { kind: 'stablecoin', chain: 'base' },
          identifier: 'operator@okhdfcbank',
          currency: 'INR',
          status: 'unverified',
          verification: { evidence: 'none' },
          limitMinor: null,
          allowanceCapMinor: null,
          allowanceRemainingMinor: null,
          allowanceReportingEnabled: false,
          policyEpoch: 0,
          verificationLabel: 'unverified',
          statusName: 'unverified',
        });
      });
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'View wallet' }).first().click();
      await page.waitForSelector('text=Scope: operator', { timeout: 15000 });
      await page.getByPlaceholder('e.g. op-main-base').first().fill('op-rail-upi');
      await page.getByPlaceholder('Public address or rail identifier').first().fill('operator@okhdfcbank');
      await page.getByPlaceholder('e.g. USDC or INR').first().fill('INR');
      await page.getByRole('button', { name: 'Register for this operator' }).click();
      await page.waitForSelector('text=Wallet registered.', { timeout: 15000 });
    },
  },
  {
    // Fiat rails (story N5): the rails console — region switches
    // as served, the UPI invoices with one held in fee_owed, and
    // one panel per rail family. The flow drives the KHQR panel:
    // a payer claim is recorded (state claimed, never confirmed),
    // then the operator confirm lands with the served confirmed
    // state and its confirmation source. N8 adds unified checkout
    // creation on this existing checkout surface.
    name: 'fiat-rails',
    path: '/fiat-rails',
    waitFor: 'Held in fee_owed: the payment arrived, but the platform fee pull could not be collected yet',
    search: true,
    routes: async (page) => {
      await page.route('**/api/rbac/me', (route) =>
        fulfillJson(route, 200, {
          role: 'operator_admin',
          permissions: [
            { resource: 'fiat', action: 'read' },
            { resource: 'project', action: 'read' },
            { resource: 'project', action: 'create' },
          ],
        }),
      );
      await page.route('**/api/projects/p1/checkout/unified', (route) =>
        fulfillJson(route, 201, {
          id: 'uni-1',
          projectId: 'p1',
          paymentId: 'pay-1',
          fiatInvoiceId: 'fiat-1',
          status: 'open',
          closedVia: null,
          closedBy: null,
          closedAt: null,
          checkoutLink: '/api/checkout/unified/uni-1',
          qrPayload: '/api/checkout/unified/uni-1',
          createdAt: '2027-01-01T00:00:00Z',
        }),
      );
      await page.route('**/api/fiat/khqr/payments/inv-9/claim', (route) =>
        fulfillJson(route, 200, {
          invoiceId: 'inv-9',
          rail: 'khqr',
          merchantId: null,
          accountScope: 'operator',
          amountMinor: 1200,
          currency: 'USD',
          fxRateRef: null,
          state: 'claimed',
          confirmationSource: 'payer claim',
        }),
      );
      await page.route('**/api/fiat/khqr/payments/inv-9/confirm', (route) =>
        fulfillJson(route, 200, {
          invoiceId: 'inv-9',
          rail: 'khqr',
          merchantId: null,
          accountScope: 'operator',
          amountMinor: 1200,
          currency: 'USD',
          fxRateRef: null,
          state: 'confirmed',
          confirmationSource: 'operator confirmation',
        }),
      );
      // Packet E2 routes on this page: the exchange conversion
      // attempt is refused with the parked reason (503, exactly
      // as exchange_convert serves it), and the sandbox ledger
      // answers its quote (feeMinor as the ledger serves it), a
      // pending collection and its simulated failure.
      await page.route('**/api/fiat/exchange/convert', (route) =>
        fulfillJson(route, 503, {
          error:
            'parked: no global exchange offers a sandbox/test API without account signup and KYC, which are out of scope; the missing step is an operator-owned KYC-completed exchange account with a trade-only API key issued inside it',
        }),
      );
      await page.route('**/api/fiat/sandbox/quote', (route) =>
        fulfillJson(route, 200, { amountMinor: 50000, currency: 'INR', feeMinor: 1500, sandbox: true }),
      );
      await page.route('**/api/fiat/sandbox/collections/sandbox-order-1/simulate-failure', (route) =>
        fulfillJson(route, 200, {
          id: 'sandbox-order-1',
          amountMinor: 50000,
          currency: 'INR',
          status: 'simulated_failure',
          sandbox: true,
        }),
      );
      await page.route('**/api/fiat/sandbox/collections', (route) =>
        fulfillJson(route, 201, {
          id: 'sandbox-order-1',
          amountMinor: 50000,
          currency: 'INR',
          status: 'pending',
          sandbox: true,
        }),
      );
    },
    flow: async (page) => {
      const khqr = page.locator('section', { has: page.getByRole('heading', { name: 'KHQR (Cambodia)' }) });
      await khqr.getByLabel('Invoice identifier').nth(1).fill('inv-9');
      await khqr.getByLabel('Payer reference').fill('REF-1');
      await khqr.getByRole('button', { name: 'Record claim' }).click();
      await page.waitForSelector('text=State: claimed', { timeout: 15000 });
      await khqr.getByLabel('Invoice identifier').last().fill('inv-9');
      await khqr.getByRole('button', { name: 'Confirm payment' }).click();
      await page.waitForSelector('text=State: confirmed', { timeout: 15000 });
      const checkout = page.locator('section', { has: page.getByRole('heading', { name: 'Unified checkout' }) });
      await checkout.getByLabel('Payment identifier').fill('pay-1');
      await checkout.getByLabel('Fiat invoice identifier').fill('fiat-1');
      await checkout.getByRole('button', { name: 'Create unified checkout' }).click();
      await page.waitForSelector('text=Checkout uni-1', { timeout: 15000 });
      // Packet E2: the exchange attempt lands on the node's
      // parked refusal, and the sandbox flow runs quote (served
      // fee) → pending collection → simulated failure, on the
      // test-only surface.
      const exchange = page.locator('section', { has: page.getByRole('heading', { name: 'Exchange conversion' }) });
      await exchange.getByRole('button', { name: 'Try conversion' }).click();
      await page.waitForSelector('text=The node refused that action: parked: no global exchange offers', {
        timeout: 15000,
      });
      const sandbox = page.locator('section', {
        has: page.getByRole('heading', { name: 'Sandbox collections (test only)' }),
      });
      await sandbox.getByLabel('Amount (minor units)').first().fill('50000');
      await sandbox.getByLabel('Currency').first().fill('INR');
      await sandbox.getByRole('button', { name: 'Get quote' }).click();
      await page.waitForSelector('text=fee 1500 INR (minor units), as served by the sandbox ledger', {
        timeout: 15000,
      });
      await sandbox.getByLabel('Collection identifier', { exact: true }).fill('sandbox-order-1');
      await sandbox.getByLabel('Amount (minor units)').nth(1).fill('50000');
      await sandbox.getByLabel('Currency').nth(1).fill('INR');
      await sandbox.getByRole('button', { name: 'Record sandbox collection' }).click();
      await page.waitForSelector('text=State: pending', { timeout: 15000 });
      await sandbox.getByRole('button', { name: 'Record a simulated failure' }).click();
      await page.waitForSelector('text=State: simulated_failure', { timeout: 15000 });
    },
  },
  {
    // Integrations console (story N6): one bound section per
    // integration — Whop with its payout-target panel, Shopify,
    // the card on-ramp, the on-ramp embed session reads, the
    // smart bridge and remote patch — under the fee-rule panel.
    // The flow picks the Acme project in the Whop section and
    // lands on the served payout target (address as served).
    name: 'integrations',
    path: '/integrations',
    waitFor: 'The platform fee is USD 1.00 plus 1% of the payment',
    flow: async (page) => {
      const whop = page.locator('section', { has: page.getByRole('heading', { name: 'Whop', exact: true }) });
      await whop.getByLabel('Merchant project').selectOption('p1');
      await page.waitForSelector('text=Wallet address: 0x5555555555555555555555555555555555555555', {
        timeout: 15000,
      });
    },
  },
  {
    // Channels (story N7): the per-merchant Gmail panel and the
    // email outbox viewer. The flow picks the Acme project in
    // the merchant Gmail section and lands on that merchant's
    // served connection.
    name: 'channels',
    path: '/channels',
    waitFor: 'Mailbox: operator-alerts@example.test',
    flow: async (page) => {
      const merchant = page.locator('section', {
        has: page.getByRole('heading', { name: 'Gmail — merchant mailbox' }),
      });
      await merchant.getByLabel('Merchant project').selectOption('p1');
      await page.waitForSelector('text=Mailbox: merchant-alerts@example.test', {
        timeout: 15000,
      });
    },
  },
  {
    // Risk and operations (story N8): the blacklist monitor,
    // analytics funnel, live events feed and platform collector
    // proposal. Off-ramp oversight and unified checkout creation
    // are proven in their existing Conversions and Fiat rails
    // surfaces above.
    name: 'risk-operations',
    path: '/risk-operations',
    waitFor: 'manual review',
    routes: async (page) => {
      await page.route('**/api/rbac/me', (route) =>
        fulfillJson(route, 200, {
          role: 'operator_admin',
          permissions: [
            { resource: 'blacklist', action: 'read' },
            { resource: 'blacklist', action: 'update' },
            { resource: 'collector', action: 'read' },
            { resource: 'fiat', action: 'read' },
            { resource: 'fiat', action: 'update' },
            { resource: 'project', action: 'read' },
            { resource: 'project', action: 'create' },
          ],
        }),
      );
      await page.routeWebSocket('**/api/events/ws', (socket) => {
        socket.send(JSON.stringify({ type: 'event', topic: 'invoice', payload: 'paid' }));
      });
      await page.route('**/api/blacklist/pause', async (route) => {
        await new Promise((resolve) => setTimeout(resolve, 500));
        return fulfillJson(route, 200, {
          chainId: 84532,
          scopeKind: 'platform',
          scopeId: '00000000-0000-0000-0000-000000000000',
          paused: true,
        });
      });
      await page.route('**/api/platform-collector/safe-proposal', (route) =>
        fulfillJson(route, 200, {
          chainId: 84532,
          safe: '0x1111111111111111111111111111111111111111',
          proposal: { version: '1.0' },
        }),
      );
    },
    flow: async (page) => {
      await page.waitForSelector('text=invoice', { timeout: 15000 });
      const blacklist = page.locator('section', {
        has: page.getByRole('heading', { name: 'Blacklist monitor' }),
      });
      await blacklist.getByLabel('Chain identifier').fill('84532');
      await blacklist.getByRole('button', { name: 'Pause new invoices' }).click();
      await blacklist.getByRole('button', { name: 'Loading' }).waitFor({ timeout: 15000 });
      await page.screenshot({ path: join(OUT, 'risk-operations-during-pause-desktop-light.png'), fullPage: true });
      await page.waitForSelector('text=Paused: chain 84532, scope platform.', { timeout: 15000 });
      const collector = page.locator('section', {
        has: page.getByRole('heading', { name: 'Platform collector Safe proposal' }),
      });
      await collector.getByLabel('Chain identifier').fill('84532');
      await collector.getByRole('button', { name: 'Build Safe proposal' }).click();
      await page.waitForSelector('text=Safe: 0x1111111111111111111111111111111111111111', { timeout: 15000 });
    },
  },
  {
    // Packet E8: Payouts list + create screen.
    name: 'payouts',
    path: '/payouts',
    waitFor: '2.50 USDC · Base Sepolia testnet',
    routes: async (page) => {
      const draft = {
        id: 'po-1',
        tenantId: 't-1',
        projectId: 'p1',
        chainId: 84532,
        tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
        tokenSymbol: 'USDC',
        tokenDecimals: 6,
        amount: '2500000',
        recipientAddress: '0x4444444444444444444444444444444444444444',
        recipientChecksum: '0x4444444444444444444444444444444444444444',
        makerUserId: 'u-1',
        approverUserId: null,
        status: 'draft',
        idempotencyKey: 'key-1',
        txHash: null,
        createdAt: '2026-12-30T10:00:00Z',
        approvedAt: null,
        updatedAt: '2026-12-30T10:00:00Z',
      };
      await page.route('**/api/rbac/me', (route) =>
        fulfillJson(route, 200, {
          role: 'operator_admin',
          permissions: [
            { resource: 'project', action: 'read' },
            { resource: 'payout', action: 'read' },
            { resource: 'payout', action: 'create' },
          ],
        }),
      );
      await page.route('**/api/payouts*', (route) => {
        if (route.request().method() === 'GET') {
          return fulfillJson(route, 200, { payouts: [draft], count: 1 });
        }
        if (route.request().method() === 'POST') {
          return fulfillJson(route, 201, { ...draft, id: 'po-2', idempotencyKey: 'key-2' });
        }
        return route.continue();
      });
    },
    flow: async (page) => {
      await page.getByLabel('Token contract address').fill('0x036cbd53842c5426634e7929541ec2318f3dcf7e');
      await page.getByLabel('Token symbol').fill('USDC');
      await page.getByLabel('Token decimals').fill('6');
      await page.getByLabel('Amount (minor units)').fill('2500000');
      await page.getByLabel('Recipient address').fill('0x4444444444444444444444444444444444444444');
      await page.getByLabel('Idempotency key').fill('key-2');
      await page.getByRole('button', { name: 'Create draft payout' }).click();
      await page.waitForSelector('text=Draft payout po-2 created.', { timeout: 15000 });
    },
  },
  {
    // Packet E8: Payout detail + OTP -> approve -> submit (501 refusal) lifecycle.
    name: 'payout-detail',
    path: '/payouts/po-1?projectId=p1',
    waitFor: '2.50 USDC',
    routes: async (page) => {
      let current = {
        id: 'po-1',
        tenantId: 't-1',
        projectId: 'p1',
        chainId: 84532,
        tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
        tokenSymbol: 'USDC',
        tokenDecimals: 6,
        amount: '2500000',
        recipientAddress: '0x4444444444444444444444444444444444444444',
        recipientChecksum: '0x4444444444444444444444444444444444444444',
        makerUserId: 'u-1',
        approverUserId: null,
        status: 'draft',
        idempotencyKey: 'key-1',
        txHash: null,
        createdAt: '2026-12-30T10:00:00Z',
        approvedAt: null,
        updatedAt: '2026-12-30T10:00:00Z',
      };
      await page.route('**/api/rbac/me', (route) =>
        fulfillJson(route, 200, {
          role: 'operator_admin',
          permissions: [
            { resource: 'project', action: 'read' },
            { resource: 'payout', action: 'read' },
            { resource: 'payout', action: 'update' },
            { resource: 'payout', action: 'approve' },
          ],
        }),
      );
      await page.route('**/api/payouts/po-1/otp', (route) =>
        fulfillJson(route, 200, {
          payoutId: 'po-1',
          otpCode: '123456',
          expiresAt: '2026-12-30T10:10:00Z',
          delivery: 'dev-mode response (testnet only)',
        }),
      );
      await page.route('**/api/payouts/po-1/approve', (route) => {
        current = {
          ...current,
          approverUserId: 'u-2',
          status: 'approved',
          approvedAt: '2026-12-30T10:05:00Z',
          updatedAt: '2026-12-30T10:05:00Z',
        };
        return fulfillJson(route, 200, current);
      });
      await page.route('**/api/payouts/po-1/submit', (route) =>
        fulfillJson(route, 501, {
          error: 'not submitted: no chain submitter is wired in this packet; txHash stays null',
        }),
      );
      await page.route('**/api/payouts/po-1?projectId=*', (route) => fulfillJson(route, 200, current));
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Issue one-time code' }).click();
      await page.waitForSelector('text=Dev/testnet one-time code: 123456', { timeout: 15000 });
      await page.getByRole('button', { name: 'Approve payout' }).click();
      await page.waitForSelector('text=Payout approved.', { timeout: 15000 });
      await page.getByRole('button', { name: 'Submit payout' }).click();
      await page.waitForSelector('text=not submitted: no chain submitter is wired in this packet; txHash stays null', {
        timeout: 15000,
      });
    },
  },
  {
    // Public checkout (E1, re-proved by story N2): standalone payer
    // surface, no operator sign-in. The flow drives the page's own
    // QR mode toggle — no address shortcut past its controls.
    name: 'checkout',
    path: '/checkout/pay-1',
    waitFor: 'Amount still to pay',
    flow: async (page) => {
      await page.getByRole('button', { name: 'Address only' }).click();
      await page.waitForSelector('text=address-only code does not carry the coin, network or amount', {
        timeout: 15000,
      });
    },
    routes: async (page) => {
      await page.route('**/api/checkout/unified/pay-1', (route) =>
        fulfillJson(route, 404, { error: 'checkout not found' }),
      );
      await page.route('**/api/checkout/pay-1', (route) =>
        fulfillJson(route, 200, {
          payment: {
            id: 'pay-1',
            projectId: 'p1',
            chainId: 84532,
            tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
            tokenSymbol: 'USDC',
            tokenDecimals: 6,
            depositAddress: '0x2222222222222222222222222222222222222222',
            orderId: 'ord-1',
            baseAmount: '10000000',
            expectedAmount: '10000000',
            receivedAmount: '0',
            remainingAmount: '10000000',
            netAmount: '8700000',
            operatorFee: '200000',
            platformFee: '1100000',
            feePayerMode: 'merchant_absorbs',
            status: 'pending',
            confirmations: 0,
            expiresAt: new Date(Date.now() + 15 * 60 * 1000).toISOString(),
          },
        }),
      );
      await page.route('**/api/checkout/pay-1/qr.svg*', (route) =>
        route.fulfill({
          status: 200,
          contentType: 'image/svg+xml',
          body: '<svg xmlns="http://www.w3.org/2000/svg" width="220" height="220"><rect width="220" height="220" fill="#fff"/></svg>',
        }),
      );
    },
  },
  {
    // Unified checkout (E1, re-proved by story N2): choose step across crypto, UPI, card on-ramp, Whop.
    name: 'checkout-unified',
    path: '/checkout/uni-1',
    waitFor: 'Choose how to pay',
    routes: async (page) => {
      await page.route('**/api/checkout/unified/uni-1', (route) =>
        fulfillJson(route, 200, {
          checkout: {
            id: 'uni-1',
            projectId: 'p1',
            paymentId: 'pay-1',
            fiatInvoiceId: 'fiat-1',
            status: 'open',
            checkoutLink: '/api/checkout/unified/uni-1',
            qrPayload: '/api/checkout/unified/uni-1',
            createdAt: new Date().toISOString(),
            options: [
              { rail: 'crypto', tokenSymbol: 'USDC', chainId: 84532, expectedAmount: '10000000' },
              { rail: 'fiat', currency: 'INR', amountFiatMinor: 85000 },
            ],
          },
        }),
      );
      await page.route('**/api/checkout/pay-1', (route) =>
        fulfillJson(route, 200, {
          payment: {
            id: 'pay-1',
            projectId: 'p1',
            chainId: 84532,
            tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
            tokenSymbol: 'USDC',
            tokenDecimals: 6,
            depositAddress: '0x2222222222222222222222222222222222222222',
            orderId: 'ord-uni-1',
            baseAmount: '10000000',
            expectedAmount: '10000000',
            receivedAmount: '0',
            remainingAmount: '10000000',
            netAmount: '8700000',
            operatorFee: '200000',
            platformFee: '1100000',
            feePayerMode: 'merchant_absorbs',
            status: 'pending',
            confirmations: 0,
            expiresAt: new Date(Date.now() + 15 * 60 * 1000).toISOString(),
          },
        }),
      );
      await page.route('**/api/checkout/unified/uni-1/qr.svg*', (route) =>
        route.fulfill({
          status: 200,
          contentType: 'image/svg+xml',
          body: '<svg xmlns="http://www.w3.org/2000/svg" width="220" height="220"><rect width="220" height="220" fill="#fff"/></svg>',
        }),
      );
      await page.route('**/api/checkout/unified/uni-1/card-session', (route) =>
        fulfillJson(route, 503, { error: 'card on-ramp is not configured: onramp_provider is not set' }),
      );
      await page.route('**/api/checkout/unified/uni-1/choose', (route) =>
        fulfillJson(route, 200, {
          rail: 'crypto',
          depositAddress: '0x2222222222222222222222222222222222222222',
          expectedAmount: '10000000',
          tokenSymbol: 'USDC',
          chainId: 84532,
          qrSvgUrl: '/api/checkout/pay-1/qr.svg',
        }),
      );
      await page.route('**/api/checkout/pay-1/qr.svg*', (route) =>
        route.fulfill({
          status: 200,
          contentType: 'image/svg+xml',
          body: '<svg xmlns="http://www.w3.org/2000/svg" width="220" height="220"><rect width="220" height="220" fill="#fff"/></svg>',
        }),
      );
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Pay by card (on-ramp)' }).click();
      await page.waitForSelector('text=onramp_provider is not set', { timeout: 15000 });
      await page.getByRole('button', { name: 'Pay with crypto (USDC)' }).click();
      await page.waitForSelector('text=Deposit address for this invoice only', { timeout: 15000 });
    },
  },
];

const browser = await chromium.launch({ args: ['--no-sandbox'] });
let failures = 0;
for (const pageDef of PAGES) {
  for (const cell of CELLS) {
    const context = await browser.newContext({ viewport: cell.viewport });
    // The app persists the theme in the sr-theme cookie (never in web
    // storage), so the proof sets the theme the same way the app does.
    await context.addCookies([{ name: 'sr-theme', value: cell.theme, url: base }]);
    const page = await context.newPage();
    const errors = [];
    page.on('pageerror', (err) => errors.push(String(err)));
    // Per-page route fixtures (the standalone auth pages) install
    // before navigation; `state` carries the signed-in flip the form
    // flows perform.
    const state = { authed: false };
    if (pageDef.routes) {
      await pageDef.routes(page, state);
    }
    await page.goto(base + pageDef.path, { waitUntil: 'networkidle' });
    await page.waitForSelector('text=' + pageDef.waitFor, { timeout: 15000 });
    if (pageDef.search) {
      await page.getByLabel('Search merchant data').waitFor({ timeout: 15000 });
    }
    // No element may overflow the viewport horizontally (the standing
    // no-overflow rule), on any cell.
    const overflow = await page.evaluate(() => {
      const iw = window.innerWidth;
      let worst = 0;
      document.querySelectorAll('*').forEach((el) => {
        const r = el.getBoundingClientRect();
        if (r.right > worst) worst = r.right;
      });
      return worst - iw;
    });
    const file = pageDef.name + '-' + cell.name + '.png';
    await page.screenshot({ path: join(OUT, file), fullPage: true });
    console.log(file, '| page errors:', errors.length, '| horizontal overflow px:', Math.max(0, Math.round(overflow)));
    if (errors.length > 0 || overflow > 1) failures += 1;
    // Keyboard focus must be visible (quality floor): one Tab stop in
    // the desktop-light cell of each page must land on an element whose
    // computed outline is drawn (the :focus-visible rule in index.css).
    if (cell.name === 'desktop-light') {
      await page.keyboard.press('Tab');
      const focus = await page.evaluate(() => {
        const el = document.activeElement;
        if (!el || el === document.body) return { focused: false, style: 'none', width: '0px' };
        const cs = getComputedStyle(el);
        return { focused: true, style: cs.outlineStyle, width: cs.outlineWidth };
      });
      const focusOk = focus.focused && focus.style !== 'none' && focus.width !== '0px';
      console.log(pageDef.name, '| keyboard focus visible:', focusOk, JSON.stringify(focus));
      if (!focusOk) failures += 1;
      // The form flow (standalone auth pages) runs in this cell: it
      // must land where the retired shell landed, with no page errors.
      if (pageDef.flow) {
        await pageDef.flow(page);
        const flowErrors = errors.length;
        const flowFile = pageDef.name + '-after-flow-' + cell.name + '.png';
        await page.screenshot({ path: join(OUT, flowFile), fullPage: true });
        console.log(flowFile, '| flow completed | page errors:', flowErrors);
        if (flowErrors > 0) failures += 1;
      }
    }
    await context.close();
  }
}
// Navigation journey (NAV-CLOSE packet): the per-page cells above
// reach every screen by direct address; this journey is the proof
// that a user can CLICK through the shell. In every cell it signs
// in through the real login form, then moves by clicking — the
// left rail on desktop, the bottom nav and the mobile menu sheet
// on mobile — through Overview, Merchants, Secrets, Permissions,
// Users, Settings and the Catalogue, asserting at every stop that
// the destination renders its real content and never the
// placeholder page (whose migration note is the failure marker).
// The one page the NAV-CLOSE packet's planned marking still
// covers (merchant-view) must appear in the nav as a labelled
// entry and never as a link, so no nav-reachable route can land
// on the placeholder. Fiat-rails, the other page that packet
// marked planned, is a built screen from story N5 and is a
// journey stop of its own. The journey ends by signing out
// through the shell's own Log out control and landing back on the
// login page. From this packet on, the journey is part of the
// proof script's standard run.
const JOURNEY_PERMISSIONS = [
  ['dashboard', 'read'],
  ['collector', 'read'],
  ['blacklist', 'read'],
  ['blacklist', 'update'],
  ['merchant', 'create'],
  ['project', 'read'],
  ['project', 'create'],
  ['sweep', 'read'],
  ['invoice', 'read'],
  ['invoice', 'create'],
  ['wallet', 'read'],
  ['payout', 'read'],
  ['fiat', 'read'],
  ['fiat', 'update'],
  ['api_key', 'read'],
  ['user', 'read'],
  ['policy', 'read'],
  ['secret_rotation', 'read'],
  ['remote_patch', 'read'],
].map(([resource, action]) => ({ resource, action }));

const JOURNEY_STOPS = [
  { id: 'overview', label: 'Overview', bottomLabel: 'Overview', path: '/', waitFor: 'Get set up' },
  { id: 'merchants', label: 'All merchants', bottomLabel: 'Merchants', path: '/merchants', waitFor: 'Operator commission so far: 0.20.' },
  { id: 'secret-manager', label: 'Secrets', path: '/secret-manager', waitFor: 'proof-exchange-key' },
  { id: 'permissions', label: 'Permissions', path: '/permissions', waitFor: 'Enforced Casbin policy', search: true },
  { id: 'users', label: 'Users', path: '/users', waitFor: 'Root owner. Two-factor is on.' },
  { id: 'settings', label: 'Settings', path: '/settings', waitFor: 'Testnet. No real money moves on this dashboard.' },
  { id: 'catalogue', label: 'Component catalogue', path: '/catalogue', waitFor: 'Component catalogue' },
  { id: 'fiat-rails', label: 'Fiat rails', path: '/fiat-rails', waitFor: 'Region switches' },
];
const PLACEHOLDER_MARKER = 'This page is part of the framework migration.';

async function runJourney(cell) {
  const mobile = cell.name.startsWith('mobile');
  const context = await browser.newContext({ viewport: cell.viewport });
  await context.addCookies([{ name: 'sr-theme', value: cell.theme, url: base }]);
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (err) => errors.push(String(err)));
  // The journey's fixture world: the same stateful sign-in flip
  // the Login cell proves, plus the RBAC and secret-manager reads
  // the shell and the Admin screens need. Every other read comes
  // from the shared FIXTURES the per-page cells already use.
  const state = { authed: false };
  await page.route('**/api/auth/setup-status', (route) =>
    fulfillJson(route, 200, {
      initialized: true,
      requiresSetupToken: false,
      user: state.authed ? PROOF_USER : null,
      canRefresh: false,
    }),
  );
  await page.route('**/api/auth/login', (route) => {
    state.authed = true;
    return fulfillJson(route, 200, { user: PROOF_USER });
  });
  await page.route('**/api/auth/logout', (route) => {
    state.authed = false;
    return fulfillJson(route, 200, {});
  });
  await page.route('**/api/rbac/me', (route) =>
    fulfillJson(route, 200, { role: 'operator_admin', permissions: JOURNEY_PERMISSIONS }),
  );
  await page.route('**/api/secrets*', (route) =>
    fulfillJson(route, 200, {
      secrets: [
        { name: 'proof-exchange-key', path: 'file/proof-exchange-key', createdUnix: 1767000000, expiresUnix: null },
      ],
      total: 1,
      limit: 25,
      offset: 0,
      badEntries: [],
    }),
  );
  await page.route('**/api/rbac/roles', (route) =>
    fulfillJson(route, 200, {
      roles: [{ id: 'operator_admin', label: 'Operator admin', scope: 'tenant', grantedCount: 1 }],
    }),
  );
  await page.route('**/api/rbac/roles/operator_admin', (route) =>
    fulfillJson(route, 200, {
      role: { id: 'operator_admin', label: 'Operator admin', scope: 'tenant' },
      granted: [{ resource: 'dashboard', action: 'read' }],
      available: [],
    }),
  );
  await page.route('**/api/rbac/policies', (route) =>
    fulfillJson(route, 200, {
      policies: [{ scope: 'tenant', role: 'operator_admin', domain: '*', resource: 'dashboard', action: 'read' }],
    }),
  );
  await page.route('**/api/rbac/assignments', (route) =>
    fulfillJson(route, 200, { users: [], memberships: [], projects: [] }),
  );
  await page.route('**/api/rbac/audit', (route) => fulfillJson(route, 200, { events: [] }));

  const rail = page.locator('aside[aria-label="Operator menu"]');
  const bottomNav = page.locator('nav[aria-label="Main menu"]');
  const sheet = page.getByRole('dialog', { name: 'All menu items' });
  const openSheet = async () => {
    await bottomNav.getByRole('button', { name: 'Menu', exact: true }).click();
    await sheet.waitFor({ state: 'visible', timeout: 15000 });
  };
  // Click a stop's nav entry from the surface this cell uses: the
  // rail on desktop; on mobile the bottom nav for its fixed
  // entries (Overview, Merchants) and the menu sheet for the rest.
  const clickStop = async (stop) => {
    if (!mobile) {
      await rail.getByRole('link', { name: stop.label, exact: true }).click();
    } else if (stop.bottomLabel) {
      await bottomNav.getByRole('link', { name: stop.bottomLabel, exact: true }).click();
    } else {
      await openSheet();
      await sheet.getByRole('link', { name: stop.label, exact: true }).click();
    }
  };
  const assertStop = async (stop) => {
    // Scoped to <main>: a stop's marker can also be its own nav
    // label (the catalogue is both), and on mobile the hidden rail
    // copy of that label would otherwise be the first match.
    await page.waitForSelector('main >> text=' + stop.waitFor, { timeout: 15000 });
    const path = new URL(page.url()).pathname;
    if (path !== stop.path) {
      throw new Error('journey stop ' + stop.id + ': expected path ' + stop.path + ', landed on ' + path);
    }
    const placeholderHits = await page.getByText(PLACEHOLDER_MARKER).count();
    if (placeholderHits > 0) {
      throw new Error('journey stop ' + stop.id + ': landed on the placeholder page');
    }
    await page.screenshot({ path: join(OUT, 'journey-' + stop.id + '-' + cell.name + '.png'), fullPage: true });
  };
  // The planned entries are labelled, never links — checked in the
  // surface this cell navigates with (rail on desktop, the menu
  // sheet on mobile).
  const assertPlannedNotLinked = async (navRoot) => {
    // Merchant view is the one remaining planned entry (DESIGN
    // §2 D6): labelled, never a link. Fiat rails was the second
    // planned entry until story N5 built its screen; it is now a
    // journey stop of its own (see JOURNEY_STOPS), reached by
    // clicking its nav link like every other built screen.
    for (const plannedPath of ['/merchant-view']) {
      const links = await navRoot.locator('a[href="' + plannedPath + '"]').count();
      if (links > 0) {
        throw new Error('planned route ' + plannedPath + ' is still rendered as a nav link');
      }
    }
    await navRoot.getByText('Merchant view (planned)').waitFor({ state: 'visible', timeout: 15000 });
    await navRoot.getByRole('link', { name: 'Fiat rails', exact: true }).waitFor({ state: 'visible', timeout: 15000 });
  };

  // Sign in through the real login flow and land on the Overview.
  await page.goto(base + '/login', { waitUntil: 'networkidle' });
  await page.waitForSelector('text=Sign in securely', { timeout: 15000 });
  await page.getByLabel('Email').fill('operator@sweeproute.test');
  await page.getByLabel('Password').fill('a-long-password');
  await page.getByRole('button', { name: 'Sign in securely' }).click();
  await assertStop(JOURNEY_STOPS[0]);

  if (mobile) {
    await openSheet();
    await assertPlannedNotLinked(sheet);
    await sheet.getByRole('button', { name: 'Close', exact: true }).click();
    await sheet.waitFor({ state: 'detached', timeout: 15000 });
  } else {
    await assertPlannedNotLinked(rail);
  }

  for (const stop of JOURNEY_STOPS.slice(1)) {
    await clickStop(stop);
    await assertStop(stop);
  }
  // Back to the Overview by click, then out through the shell's
  // own Log out control (the rail's on desktop, the sheet's on
  // mobile).
  await clickStop(JOURNEY_STOPS[0]);
  await assertStop(JOURNEY_STOPS[0]);
  if (mobile) {
    await openSheet();
    await sheet.getByRole('button', { name: 'Log out', exact: true }).click();
  } else {
    await rail.getByRole('button', { name: 'Log out', exact: true }).click();
  }
  await page.waitForSelector('text=Sign in securely', { timeout: 15000 });
  const outPath = new URL(page.url()).pathname;
  if (outPath !== '/login') {
    throw new Error('journey sign-out: expected /login, landed on ' + outPath);
  }
  if (errors.length > 0) {
    throw new Error('journey page errors: ' + errors.join(' | '));
  }
  await context.close();
}

for (const cell of CELLS) {
  try {
    await runJourney(cell);
    console.log(
      'journey-' + cell.name,
      '| sign in,',
      JOURNEY_STOPS.length,
      'clicked stops, sign out | planned entries labelled, not linked | no placeholder landings | page errors: 0',
    );
  } catch (err) {
    failures += 1;
    console.error('journey-' + cell.name, '| FAILED:', err instanceof Error ? err.message : String(err));
  }
}
// Reduced motion (quality floor): with the media query emulated, the
// page must load clean and no animation may be running (index.css
// kills transitions and animations under prefers-reduced-motion).
{
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    reducedMotion: 'reduce',
  });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (err) => errors.push(String(err)));
  await page.goto(base + '/', { waitUntil: 'networkidle' });
  await page.waitForSelector('text=Get set up', { timeout: 15000 });
  const motion = await page.evaluate(() => ({
    matches: window.matchMedia('(prefers-reduced-motion: reduce)').matches,
    running: document.getAnimations().filter((a) => a.playState === 'running').length,
  }));
  const motionOk = motion.matches && motion.running === 0 && errors.length === 0;
  console.log('reduced-motion cell | media query matched:', motion.matches, '| running animations:', motion.running, '| page errors:', errors.length);
  if (!motionOk) failures += 1;
  await context.close();
}
// Cloud edition cells (story C1, extended by C3, C6, C2, C5 and
// C4): the C1 operator list, create and detail screens; the three
// C3 screens; the C6 secret status screen; the C2 scoped keys
// screen; the C5 audit log screen and the C4 deployments and
// policies screens in the cloud edition's own build, four cells
// each. A cell signs in
// through the real cloud login form from the deep link, proves the
// hard-refresh behaviour (the in-memory session ends; the login
// returns the visitor to the same screen), then checks overflow
// and screenshots. The desktop-light cell also runs the screen's
// action flow against intercepted answers in the Worker's shapes.
// Story C2's issued-key fixture: a 64-char hex string in the
// Worker's secretHex shape, built at runtime so no key-shaped
// literal sits in the source (the secret scan reads one as a
// generic API key otherwise). Fixture only — never a real key.
const PROOF_ISSUED_SECRET_HEX = 'ab12'.repeat(16);
const CLOUD_PAGES = [
  {
    // The Worker has no direct GET-by-id route; the detail screen
    // resolves its id against the complete paginated operator list.
    name: 'cloud-operators',
    path: '/operators',
    waitFor: 'Proof Operator',
    flow: async (page) => {
      await page.getByRole('link', { name: 'View operator' }).click();
      await page.waitForURL('**/operators/0x1111111111111111111111111111111111111111', {
        timeout: 15000,
      });
      await page.waitForSelector('text=Operator ID: 0x1111111111111111111111111111111111111111', {
        timeout: 15000,
      });
    },
  },
  {
    name: 'cloud-operator-create',
    path: '/operators/new',
    waitFor: 'Create operator',
    routes: async (page) => {
      await page.route('**/admin/operators*', async (route) => {
        if (route.request().method() !== 'POST') {
          return route.continue();
        }
        const body = route.request().postDataJSON() ?? {};
        return fulfillJson(route, 201, {
          id: '0x1111111111111111111111111111111111111111',
          name: body.name,
          operatorCollector: body.operatorCollector,
          status: 'active',
          policyEpoch: 0,
          createdAt: '2026-12-31T12:00:00.000Z',
        });
      });
    },
    flow: async (page) => {
      await page.getByLabel('Operator name').fill('Proof Operator');
      await page.getByLabel('Operator collector address').fill('0x1111111111111111111111111111111111111111');
      await page.getByRole('button', { name: 'Create operator' }).click();
      await page.waitForSelector('text=Operator created with ID 0x1111111111111111111111111111111111111111.', {
        timeout: 15000,
      });
      await page.getByRole('link', { name: 'View created operator' }).click();
      await page.waitForURL('**/operators/0x1111111111111111111111111111111111111111', {
        timeout: 15000,
      });
      await page.waitForSelector('text=Operator ID: 0x1111111111111111111111111111111111111111', {
        timeout: 15000,
      });
    },
  },
  {
    name: 'cloud-operator-detail',
    path: '/operators/0x1111111111111111111111111111111111111111',
    waitFor: 'Operator ID: 0x1111111111111111111111111111111111111111',
  },
  {
    name: 'cloud-regions',
    path: '/regions',
    waitFor: 'Not decided',
    arrive: async (page) => {
      await page.getByLabel('Operator ID').fill('op-proof');
      await page.getByRole('button', { name: 'Show switches' }).click();
    },
    routes: async (page) => {
      await page.route('**/admin/region-switches', (route) => {
        const method = route.request().method();
        if (method === 'PUT') {
          const body = route.request().postDataJSON() ?? {};
          return fulfillJson(route, 200, {
            status: 'updated',
            operatorId: body.operatorId,
            region: body.region,
            enabled: body.enabled,
            effectiveOn: 'next_signed_config',
          });
        }
        if (method === 'DELETE') {
          const body = route.request().postDataJSON() ?? {};
          return fulfillJson(route, 200, {
            status: 'cleared',
            operatorId: body.operatorId,
            region: body.region,
            effectiveOn: 'next_signed_config',
          });
        }
        return route.continue();
      });
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Clear decision' }).first().click();
      await page.waitForSelector('text=Decision cleared.', { timeout: 15000 });
      await page.getByRole('button', { name: 'Turn on' }).first().click();
      await page.waitForSelector('text=Switch updated.', { timeout: 15000 });
    },
  },
  {
    // Signed config (C3): the flow publishes once into the Worker's
    // 409 publish-lock refusal (the region switches in the document
    // do not match the stored ones) and sees the refusal line, then
    // publishes again into the 201 answer and sees the epoch line.
    name: 'cloud-signed-config',
    path: '/signed-config',
    waitFor: 'Publish a signed config',
    routes: async (page, state) => {
      await page.route('**/admin/signed-config', (route) => {
        // At the /admin mount the page path IS this API path
        // (diagnosis D3): the document navigation belongs to the
        // shell, only API-shaped requests are answered here — the
        // same split the Worker makes in try_serve_ui.
        if (route.request().resourceType() === 'document') {
          return route.continue();
        }
        state.publishes = (state.publishes ?? 0) + 1;
        if (state.publishes === 1) {
          return fulfillJson(route, 409, {
            error:
              'region switch mismatch: config region switches do not match the stored region switches for this operator',
          });
        }
        return fulfillJson(route, 201, { status: 'published', operatorId: 'op-proof', epoch: 4 });
      });
    },
    flow: async (page) => {
      const doc = JSON.stringify({
        keyId: 'platform-1',
        operatorId: 'op-proof',
        epoch: 4,
        issuedAt: 1767000000,
        expiresAt: 1769600000,
        graceSecs: 0,
        revokedAt: 0,
        revocationMode: 'none',
        revocationGraceDays: 0,
        revocationReasonCode: 0,
        revocationEffectiveAt: 0,
        revocationRequestedBy: '',
        revocationSecondApprover: '',
        feePolicy: {
          defaultTerms: { flatMicros: 1000000, platformBps: 100 },
          tiers: [],
          operatorMarkupBps: 0,
          operatorBpsCap: 1500,
        },
        flags: 0,
        regionSwitches: [{ region: 'upi', enabled: true }],
        signatureHex: 'ab12',
      });
      await page.getByLabel('Signed config document (JSON)').fill(doc);
      await page.getByRole('button', { name: 'Publish signed config' }).click();
      await page.waitForSelector('text=region switch mismatch', { timeout: 15000 });
      await page.getByRole('button', { name: 'Publish signed config' }).click();
      await page.waitForSelector('text=Config published for operator op-proof, epoch 4.', {
        timeout: 15000,
      });
    },
  },
  {
    name: 'cloud-licence',
    path: '/licence',
    waitFor: 'Revoke a licence',
    routes: async (page) => {
      await page.route('**/admin/licence/revoke', (route) =>
        fulfillJson(route, 200, {
          status: 'revoked',
          operatorId: 'op-proof',
          revocationMode: 'immediate',
          revocationGraceDays: 0,
          revocationEffectiveAt: 1767000000,
          epoch: 5,
          scope: 'new_invoices_only',
        }),
      );
    },
    flow: async (page) => {
      await page.getByLabel('Operator ID').fill('op-proof');
      await page.getByRole('button', { name: 'Revoke licence' }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('button', { name: 'Revoke licence' }).click();
      await page.waitForSelector('text=Licence revoked for operator op-proof.', { timeout: 15000 });
    },
  },
  {
    // Scoped keys (C2): the flow issues a key into the intercepted
    // 201 answer and proves the secret material appears exactly
    // once on the page (the shown-once treatment), then revokes
    // the active fixture key through the confirm dialog into the
    // intercepted DELETE answer and sees the revoked line.
    name: 'cloud-keys',
    path: '/keys',
    waitFor: 'proof-node-key',
    routes: async (page) => {
      await page.route('**/admin/operators/keys', (route) => {
        const method = route.request().method();
        if (method === 'POST') {
          const body = route.request().postDataJSON() ?? {};
          return fulfillJson(route, 201, {
            keyId: body.keyId,
            operatorId: body.operatorId,
            scopes: body.scopes,
            secretHex: PROOF_ISSUED_SECRET_HEX,
          });
        }
        if (method === 'DELETE') {
          const body = route.request().postDataJSON() ?? {};
          return fulfillJson(route, 200, { status: 'revoked', keyId: body.keyId });
        }
        return route.continue();
      });
    },
    flow: async (page) => {
      const secret = PROOF_ISSUED_SECRET_HEX;
      await page.getByLabel('Key ID').fill('proof-new-key');
      await page.getByLabel('Operator ID').fill('op-proof');
      await page.getByRole('button', { name: 'Issue key' }).click();
      await page.waitForSelector('text=' + secret, { timeout: 15000 });
      const bodyText = await page.evaluate(() => document.body.innerText);
      if (bodyText.split(secret).length - 1 !== 1) {
        throw new Error('cloud-keys: the issued secret material was not rendered exactly once');
      }
      await page.getByRole('button', { name: 'Revoke key' }).first().click();
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('button', { name: 'Revoke key' }).click();
      await page.waitForSelector('text=Key proof-node-key revoked.', { timeout: 15000 });
    },
  },
  {
    // Audit log (C5): the list binds the deployed Worker's
    // audit-log route; the flow follows its cursor to the second
    // page (intercepted in admin.rs's shape) and runs a search
    // against an intercepted answer in the U3 port's shape.
    name: 'cloud-audit',
    path: '/audit',
    waitFor: 'proof-admin',
    routes: async (page) => {
      await page.route('**/admin/audit-log*', (route) => {
        const url = new URL(route.request().url());
        if (url.searchParams.get('cursor') === '42') {
          return fulfillJson(route, 200, {
            auditLogs: [
              {
                id: 41,
                chainId: 84532,
                operatorCollector: '0x1111111111111111111111111111111111111111',
                recipient: '0x2222222222222222222222222222222222222222',
                oldFlatUsdMicros: null,
                newFlatUsdMicros: 500000,
                oldPlatformBps: null,
                newPlatformBps: 100,
                oldOperatorBps: null,
                newOperatorBps: 200,
                actor: 'proof-admin-two',
                reason: null,
                createdAt: '2026-12-29T10:00:00Z',
              },
            ],
            nextCursor: null,
          });
        }
        return route.continue();
      });
      await page.route('**/admin/search*', (route) =>
        fulfillJson(route, 200, {
          results: [{ seq: 7, actor: 'proof-admin', action: 'policy.update', detail: 'weekly fee change' }],
        }),
      );
    },
    flow: async (page) => {
      await page.getByRole('button', { name: 'Show details' }).click();
      await page.waitForSelector('text=Weekly review', { timeout: 15000 });
      await page.getByRole('button', { name: 'Next page' }).click();
      await page.waitForSelector('text=proof-admin-two', { timeout: 15000 });
      await page.getByLabel('Search words').fill('weekly');
      await page.getByRole('button', { name: 'Search', exact: true }).click();
      await page.waitForSelector('text=weekly fee change', { timeout: 15000 });
    },
  },
  {
    name: 'cloud-deployments',
    path: '/deployments',
    waitFor: 'Factory deployments',
    routes: async (page, state) => {
      await page.route('**/admin/deployments', async (route) => {
        // Page path and API path collide at the /admin mount
        // (diagnosis D3): navigations continue to the shell.
        if (route.request().resourceType() === 'document') {
          return route.continue();
        }
        if (route.request().method() === 'PUT') {
          const body = route.request().postDataJSON() ?? {};
          await new Promise((resolve) => {
            state.releaseWrite = resolve;
          });
          return fulfillJson(route, 200, {
            status: 'updated',
            deployment: {
              ...body,
              factoryAddress: '0x1234567890abcdef1234567890abcdef12345678',
              initCodeHash: '0x' + 'ab'.repeat(32),
              deployedAt: '2026-12-31 12:00:00',
            },
          });
        }
        await new Promise((resolve) => {
          state.releaseRead = resolve;
        });
        return fulfillJson(route, 200, {
          deployments: [
            {
              chainId: 84532,
              factoryAddress: '0x1234567890abcdef1234567890abcdef12345678',
              initCodeHash: '0x' + 'ab'.repeat(32),
              feePolicySigner: '0x234567890abcdef1234567890abcdef123456789',
              platformCollector: '0x34567890abcdef1234567890abcdef1234567890',
              deployedAt: '2026-12-31 12:00:00',
            },
          ],
        });
      });
    },
    loading: async (page, state, cell) => {
      await page.getByRole('status', { name: 'Loading deployments…' }).waitFor();
      if (cell.name === 'desktop-light') {
        await page.screenshot({ path: join(OUT, 'cloud-deployments-loading-' + cell.name + '.png'), fullPage: true });
      }
      state.releaseRead();
    },
    flow: async (page, state) => {
      await page.getByLabel('Chain ID').fill('84532');
      await page.getByLabel('Factory address').fill('0x1234567890abcdef1234567890abcdef12345678');
      await page.getByLabel('Init code hash').fill('0x' + 'ab'.repeat(32));
      await page.getByLabel('Fee policy signer').fill('0x234567890abcdef1234567890abcdef123456789');
      await page.getByLabel('Platform collector').fill('0x34567890abcdef1234567890abcdef1234567890');
      await page.getByRole('button', { name: 'Save deployment' }).click();
      await page.getByRole('button', { name: 'Saving deployment…' }).waitFor();
      await page.screenshot({ path: join(OUT, 'cloud-deployments-saving-desktop-light.png'), fullPage: true });
      state.releaseWrite();
      await page.waitForSelector('text=Deployment stored for chain 84532.', { timeout: 15000 });
    },
  },
  {
    name: 'cloud-policies',
    path: '/policies',
    waitFor: 'Look up a fee policy',
    routes: async (page, state) => {
      await page.route('**/admin/policies*', async (route) => {
        // Page path and API path collide at the /admin mount
        // (diagnosis D3): navigations continue to the shell.
        if (route.request().resourceType() === 'document') {
          return route.continue();
        }
        if (route.request().method() === 'PUT') {
          const body = route.request().postDataJSON() ?? {};
          await new Promise((resolve) => {
            state.releaseWrite = resolve;
          });
          return fulfillJson(route, 200, {
            status: 'updated',
            policy: { ...body.policy, epoch: 9 },
          });
        }
        await new Promise((resolve) => {
          state.releaseRead = resolve;
        });
        return fulfillJson(route, 200, {
          policy: {
            chainId: 84532,
            operatorCollector: '0x1234567890abcdef1234567890abcdef12345678',
            recipient: '0x234567890abcdef1234567890abcdef123456789',
            flatFeeUsdMicros: 12345678,
            platformFeeBps: 321,
            operatorFeeBps: 654,
            epoch: 8,
          },
        });
      });
    },
    arrive: async (page) => {
      await page.getByLabel('Chain ID').fill('84532');
      await page.getByLabel('Operator collector').fill('0x1234567890abcdef1234567890abcdef12345678');
      await page.getByRole('button', { name: 'Load policy' }).click();
    },
    loading: async (page, state, cell) => {
      await page.getByRole('status', { name: 'Loading fee policy…' }).waitFor();
      if (cell.name === 'desktop-light') {
        await page.screenshot({ path: join(OUT, 'cloud-policies-loading-' + cell.name + '.png'), fullPage: true });
      }
      state.releaseRead();
    },
    flow: async (page, state) => {
      await page.waitForSelector('text=12345678', { timeout: 15000 });
      await page.getByLabel('Reason for change').fill('Policy reviewed');
      await page.getByRole('button', { name: 'Save policy' }).click();
      await page.getByRole('button', { name: 'Saving policy…' }).waitFor();
      await page.screenshot({ path: join(OUT, 'cloud-policies-saving-desktop-light.png'), fullPage: true });
      state.releaseWrite();
      await page.waitForSelector('text=Policy saved for chain 84532, epoch 9.', { timeout: 15000 });
    },
  },
  {
    // Secret status (C6): names and health states only. The flow
    // proves the write-only statement is on the screen and that the
    // fixture rows' fingerprint strings appear nowhere in the page
    // text — the screen drops value-shaped fields by construction.
    name: 'cloud-secrets',
    path: '/secrets',
    waitFor: 'API_AUTH_TOKEN',
    flow: async (page) => {
      await page.waitForSelector('text=write-only', { timeout: 15000 });
      await page.waitForSelector('text=Expiring soon', { timeout: 15000 });
      const bodyText = await page.evaluate(() => document.body.innerText);
      if (bodyText.includes('a94a8fe5ccb19ba61c4c0873d391e987982fbbd3')) {
        throw new Error('cloud-secrets: a secret fingerprint was rendered on the page');
      }
      if (bodyText.includes('b94a8fe5ccb19ba61c4c0873d391e987982fbbd3')) {
        throw new Error('cloud-secrets: a secret fingerprint was rendered on the page');
      }
    },
  },
];

async function cloudSignIn(page, path) {
  await page.waitForSelector('text=Sign in securely', { timeout: 15000 });
  const loginPath = new URL(page.url()).pathname;
  if (loginPath !== '/admin/login') {
    throw new Error('cloud sign-in: expected /admin/login, landed on ' + loginPath);
  }
  await page.getByLabel('Admin token').fill('proof-admin-token');
  await page.getByRole('button', { name: 'Sign in securely' }).click();
  await page.waitForURL('**/admin' + path, { timeout: 15000 });
}

for (const pageDef of CLOUD_PAGES) {
  for (const cell of CELLS) {
    const context = await browser.newContext({ viewport: cell.viewport });
    await context.addCookies([{ name: 'sr-theme', value: cell.theme, url: cloudBase }]);
    const page = await context.newPage();
    const errors = [];
    page.on('pageerror', (err) => errors.push(String(err)));
    const state = {};
    if (pageDef.routes) {
      await pageDef.routes(page, state);
    }
    // Deep link, signed out, at the Worker's /admin mount: the
    // gate sends the visitor to the cloud login with this page as
    // the return target.
    await page.goto(cloudBase + '/admin' + pageDef.path, { waitUntil: 'networkidle' });
    await cloudSignIn(page, pageDef.path);
    if (pageDef.arrive) {
      await pageDef.arrive(page);
    }
    if (pageDef.loading) {
      await pageDef.loading(page, state, cell);
    }
    await page.waitForSelector('text=' + pageDef.waitFor, { timeout: 15000 });
    // Hard refresh: the in-memory cloud session ends by design, so
    // the same deep link lands on the login again and signing in
    // returns to the screen.
    await page.reload({ waitUntil: 'networkidle' });
    await cloudSignIn(page, pageDef.path);
    if (pageDef.arrive) {
      await pageDef.arrive(page);
    }
    if (pageDef.loading) {
      await pageDef.loading(page, state, cell);
    }
    await page.waitForSelector('text=' + pageDef.waitFor, { timeout: 15000 });
    const overflow = await page.evaluate(() => {
      const iw = window.innerWidth;
      let worst = 0;
      document.querySelectorAll('*').forEach((el) => {
        const r = el.getBoundingClientRect();
        if (r.right > worst) worst = r.right;
      });
      return worst - iw;
    });
    const file = pageDef.name + '-' + cell.name + '.png';
    await page.screenshot({ path: join(OUT, file), fullPage: true });
    console.log(file, '| page errors:', errors.length, '| horizontal overflow px:', Math.max(0, Math.round(overflow)));
    if (errors.length > 0 || overflow > 1) failures += 1;
    if (cell.name === 'desktop-light' && pageDef.flow) {
      await pageDef.flow(page, state);
      const flowErrors = errors.length;
      const flowFile = pageDef.name + '-after-flow-' + cell.name + '.png';
      await page.screenshot({ path: join(OUT, flowFile), fullPage: true });
      console.log(flowFile, '| flow completed | page errors:', flowErrors);
      if (flowErrors > 0) failures += 1;
    }
    await context.close();
  }
}
// Defect WA-1 regression cells: one not-found cell per edition.
// Each navigates to a deliberately unknown path under that edition's
// mount (the node origin root, the cloud Worker's /admin mount) and
// asserts the designed NotFound screen — its central-text title and
// its return link, whose href carries the edition's basename — and
// that none of React Router's raw default error text appears. Before
// WA-1 both editions rendered that raw developer error page here.
const NOT_FOUND_CELLS = [
  { edition: 'node', url: base + '/definitely-not-a-page-wa1', homeHref: '/' },
  { edition: 'cloud', url: cloudBase + '/admin/definitely-not-a-page-wa1', homeHref: '/admin' },
];
for (const notFoundCell of NOT_FOUND_CELLS) {
  const cell = CELLS[0];
  const context = await browser.newContext({ viewport: cell.viewport });
  await context.addCookies([
    { name: 'sr-theme', value: cell.theme, url: notFoundCell.edition === 'cloud' ? cloudBase : base },
  ]);
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (err) => errors.push(String(err)));
  await page.goto(notFoundCell.url, { waitUntil: 'networkidle' });
  await page.waitForSelector('text=Page not found', { timeout: 15000 });
  const bodyText = await page.evaluate(() => document.body.innerText);
  const homeHref = await page
    .getByRole('link', { name: 'Back to the home page' })
    .getAttribute('href');
  const rawErrorShown =
    bodyText.includes('Unexpected Application Error') || bodyText.includes('Hey developer');
  const file = 'not-found-' + notFoundCell.edition + '-' + cell.name + '.png';
  await page.screenshot({ path: join(OUT, file), fullPage: true });
  console.log(
    file,
    '| designed page shown, return href:',
    homeHref,
    '| raw router error shown:',
    rawErrorShown,
    '| page errors:',
    errors.length,
  );
  if (errors.length > 0 || rawErrorShown || homeHref !== notFoundCell.homeHref) failures += 1;
  await context.close();
}
await browser.close();
server.close();
cloudServer.close();
if (failures > 0) {
  console.error('frontend-proof: ' + failures + ' failing cell(s)');
  process.exit(1);
}
console.log(
  'frontend-proof: ' +
    (PAGES.length + CLOUD_PAGES.length) * CELLS.length +
    ' page cells (' +
    PAGES.length * CELLS.length +
    ' node + ' +
    CLOUD_PAGES.length * CELLS.length +
    ' cloud) plus the ' +
    CELLS.length +
    '-cell navigation journey, zero page errors, no horizontal overflow, focus visible, reduced motion honoured',
);
