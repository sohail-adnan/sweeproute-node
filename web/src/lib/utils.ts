import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';

/** The one class-name combiner (shadcn/ui convention). */
export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

const DIGITS = /^\d+$/;

/**
 * Format a smallest-unit integer string for display — a faithful port of
 * formatTokenUnits() from the retired web/app.js: at least two fraction
 * digits, trailing zeros trimmed beyond that, "Unavailable" for anything
 * that is not a clean integer string. Money is strings end-to-end
 * (DESIGN section 6); this is the only place amounts are formatted.
 */
export function formatTokenUnits(rawStr: string, decimals: number | null | undefined): string {
  if (typeof rawStr !== 'string' || !DIGITS.test(rawStr)) return 'Unavailable';
  if (decimals === null || decimals === undefined || !DIGITS.test(String(decimals))) {
    return 'Unavailable';
  }
  const dec = Number(decimals);
  if (!Number.isSafeInteger(dec) || dec < 0 || dec > 36) return 'Unavailable';
  const s = BigInt(rawStr).toString().padStart(dec + 1, '0');
  if (dec === 0) return s;
  const intPart = s.slice(0, s.length - dec);
  let frac = s.slice(s.length - dec).replace(/0+$/, '');
  if (frac.length < 2) frac = frac.padEnd(2, '0');
  return intPart + '.' + frac;
}

/**
 * Convert a dollar string to a smallest-unit integer string — a
 * faithful port of dollarsToUnits() from the retired web/app.js:
 * digits with an optional fraction of at most `decimals` digits, or
 * null for anything else. The create-invoice form keeps its two
 * amount boxes in step with this and refuses a submit whose boxes
 * disagree, so the operator always sends the amount they can see.
 */
export function dollarsToUnits(dollars: string, decimals: number): string | null {
  const m = /^(\d+)(?:\.(\d+))?$/.exec(String(dollars).trim());
  if (!m) return null;
  const frac = m[2] || '';
  if (frac.length > decimals) return null;
  return (BigInt(m[1]) * 10n ** BigInt(decimals) + BigInt(frac.padEnd(decimals, '0') || '0')).toString();
}

/**
 * Convert a typed amount to a smallest-unit JSON number — a
 * faithful port of toMinorUnits() from the retired web/app.js
 * (packet F5): digits with an optional fraction of at most
 * `decimals` digits, and the result must be positive and exactly
 * representable, or null. It is a separate port rather than a
 * dollarsToUnits() reuse because the off-ramp create body carries
 * amountMinor as a number with these two extra refusals (zero and
 * beyond the safe-integer range), which the string-returning
 * helper does not make.
 */
export function toMinorUnits(value: string, decimals: number): number | null {
  const clean = String(value || '').trim();
  if (!/^\d+(\.\d+)?$/.test(clean)) return null;
  const [whole, fracRaw = ''] = clean.split('.');
  if (fracRaw.length > decimals) return null;
  const frac = (fracRaw + '0'.repeat(decimals)).slice(0, decimals);
  const units = BigInt(whole) * 10n ** BigInt(decimals) + BigInt(frac || '0');
  if (units <= 0n || units > BigInt(Number.MAX_SAFE_INTEGER)) return null;
  return Number(units);
}
