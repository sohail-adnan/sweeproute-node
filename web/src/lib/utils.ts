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
