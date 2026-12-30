// The mechanical half of DESIGN rule 1 (one token source).
// Fails (exit 1) if any file under src/ — outside the token source itself
// (src/theme/) — contains:
//   * a hex colour literal            (#175CD3, #fff)
//   * an rgb()/rgba()/hsl()/hsla() literal
//   * a Tailwind arbitrary value      (bg-[#175CD3], w-[13px], text-[15px])
//   * a Tailwind arbitrary property   ([mask-type:luminance])
// Dynamic data (for example a split bar's computed percentage width set
// through a style prop) is not a design value and is not flagged.
// A line may carry an explicit `token-lint-ignore` comment to exempt it;
// every use is visible in review and should be close to nonexistent.
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const srcRoot = join(root, 'src');

const RULES = [
  { name: 'hex colour literal', re: /#[0-9a-fA-F]{3,8}\b/ },
  { name: 'rgb/hsl colour literal', re: /\b(?:rgba?|hsla?)\(/ },
  { name: 'tailwind arbitrary value', re: /[a-z]-\[[^\]\s]*\]/ },
  { name: 'tailwind arbitrary property', re: /\[[a-z-]+:[^\]\s]*\]/ },
];

function* walk(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* walk(path);
    else if (/\.(ts|tsx|css)$/.test(entry.name)) yield path;
  }
}

let violations = 0;
for (const file of walk(srcRoot)) {
  const rel = relative(root, file);
  if (rel.startsWith(join('src', 'theme'))) continue; // the token source itself
  const lines = readFileSync(file, 'utf8').split('\n');
  lines.forEach((line, i) => {
    if (line.includes('token-lint-ignore')) return;
    for (const rule of RULES) {
      const hit = line.match(rule.re);
      if (hit) {
        violations += 1;
        console.error(`${rel}:${i + 1}  ${rule.name}: ${hit[0]}  — design values live in src/theme/tokens.json`);
      }
    }
  });
}

if (violations > 0) {
  console.error(`lint-tokens: ${violations} violation(s) of DESIGN rule 1`);
  process.exit(1);
}
console.log('lint-tokens: clean — no design literals outside src/theme/tokens.json');
