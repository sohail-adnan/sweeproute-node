// Token contrast gate (sweeproute-frontend-design quality floor):
// every text colour the design system pairs with a background must
// meet WCAG AA (4.5:1) in BOTH themes. The pairs are the ones the
// components actually use: body and muted text on paper/panel, links
// (accentInk) on paper/panel, text on the accent fill, pill text, and
// the three status tones on their tint backgrounds. The split rail's
// in-bar labels are deliberately NOT gated here: the rail carries a
// full aria-label and a legend in gated colours, so its in-bar label
// contrast is a review/OpenPencil item (named in the F0 PR).
//
// Run from the repo root: node qa/check-contrast.mjs
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const tokens = JSON.parse(readFileSync(join(root, 'web', 'src', 'theme', 'tokens.json'), 'utf8'));
const colors = tokens.color;

const PAIRS = [
  ['ink', 'paper'],
  ['ink', 'panel'],
  ['muted', 'paper'],
  ['muted', 'panel'],
  ['accentInk', 'paper'],
  ['accentInk', 'panel'],
  ['onAccent', 'accent'],
  ['ink', 'pill'],
  ['ok', 'okBg'],
  ['warn', 'warnBg'],
  ['danger', 'errBg'],
];

function luminance(hex) {
  const h = hex.replace('#', '');
  const channel = (i) => {
    const c = parseInt(h.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4);
}

function ratio(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

let failures = 0;
for (const theme of ['light', 'dark']) {
  for (const [fg, bg] of PAIRS) {
    const r = ratio(colors[fg][theme], colors[bg][theme]);
    const ok = r >= 4.5;
    if (!ok) failures += 1;
    console.log(`${ok ? 'PASS' : 'FAIL'} ${theme} ${fg} on ${bg}: ${r.toFixed(2)}:1 (needs 4.50:1)`);
  }
}
if (failures > 0) {
  console.error(`check-contrast: ${failures} pair(s) below WCAG AA`);
  process.exit(1);
}
console.log('check-contrast: all text pairs meet WCAG AA in both themes');
