// Frontend visual proof for CI (DESIGN rule 6.3): serves the built app
// (web/dist) with the node's SPA-fallback behaviour plus fixture answers
// for the API routes the Overview page reads, then runs the 4-cell
// Playwright proof (desktop + mobile x light + dark) over the Overview
// page and the component catalogue. Exits non-zero on any page error.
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
        status: 'complete',
        expectedAmount: '10000000',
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
  '/api/projects/p1/sweep-settings': { settings: [{ id: 's1' }] },
  '/api/cloud/status': { healthy: true },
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
const PAGES = [
  { name: 'overview', path: '/', waitFor: 'Get set up' },
  { name: 'catalogue', path: '/catalogue', waitFor: 'Component catalogue' },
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
console.log('frontend-proof: 8 cells, zero page errors, no horizontal overflow, focus visible, reduced motion honoured');
