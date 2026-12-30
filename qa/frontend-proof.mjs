// Frontend visual proof for CI (DESIGN rule 6.3): serves the built app
// (web/dist) with the node's SPA-fallback behaviour plus fixture answers
// for the API routes the pages read, then runs the 4-cell
// Playwright proof (desktop + mobile x light + dark) over the Overview
// page, the component catalogue and the standalone Login and Setup
// pages (packet F1), and the Money Core pages (packet F2): Invoices,
// Create invoice, Transactions, Sweeps, Watcher and Escrow. The Login
// and Setup cells carry per-page route fixtures for the boot probe,
// and their desktop-light cells also run the real form flows: a
// refused sign-in shows the plain-English line, a good sign-in and a
// completed setup land on the Overview page. The Create invoice and
// Sweeps desktop-light cells run their submit flows against an
// intercepted create/trigger answer. Exits non-zero on any page error.
//
// Run from the repo root after `cd web && npm run build`:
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
  '/health': { status: 'ok', postgres: true },
  '/api/overview': {
    user: { email: 'operator@sweeproute.test', role: 'operator_admin' },
    tenant: { name: 'Acme Payments', mode: 'hybrid', operatorCollector: '0x1111111111111111111111111111111111111111' },
  },
  '/api/projects': {
    projects: [{ id: 'p1', name: 'Acme Store', disabledAt: null, webhookUrl: 'https://merchant.example/webhook' }],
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
  '/api/projects/p1/sweep-settings': { settings: [{ id: 's1' }] },
  '/api/cloud/status': { healthy: true },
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
  // Money Core pages (packet F2): the signed-in boot fixture from
  // FIXTURES applies; each page reads its own fixture route above.
  { name: 'invoices', path: '/invoices', waitFor: 'Order inv-1001' },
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
  { name: 'escrow', path: '/escrow', waitFor: 'Escrowed: 5.00 USDC (5000000 smallest units)' },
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
await browser.close();
server.close();
if (failures > 0) {
  console.error('frontend-proof: ' + failures + ' failing cell(s)');
  process.exit(1);
}
console.log(
  'frontend-proof: ' +
    PAGES.length * CELLS.length +
    ' cells, zero page errors, no horizontal overflow, focus visible, reduced motion honoured',
);
