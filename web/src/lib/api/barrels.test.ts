// Barrel freshness (packet REG-SPLIT): lib/api/hooks.ts and
// lib/api/types.ts are generated from the per-area folders by
// scripts/gen-api-barrels.mjs and checked in. This test enumerates
// the folders with import.meta.glob and the barrels' re-export
// lines from their raw source, and fails when the two disagree —
// a new area file can never silently miss the barrel, and a stale
// re-export can never point at a deleted file.
import { describe, expect, it } from 'vitest';
import hooksBarrelText from './hooks.ts?raw';
import typesBarrelText from './types.ts?raw';

const hookFiles = Object.keys(import.meta.glob('./hooks/*.ts')).sort();
const typeFiles = Object.keys(import.meta.glob('./types/*.ts')).sort();

function barrelTargets(text: string, kind: 'hooks' | 'types'): string[] {
  return [...text.matchAll(new RegExp(`export \\* from '\\./${kind}/([a-z0-9-]+)';`, 'g'))]
    .map((m) => `./${kind}/${m[1]}.ts`)
    .sort();
}

describe('api barrels match their folders', () => {
  it('hooks barrel lists exactly the hooks folder', () => {
    expect(barrelTargets(hooksBarrelText, 'hooks')).toEqual(hookFiles);
  });

  it('types barrel lists exactly the types folder', () => {
    expect(barrelTargets(typesBarrelText, 'types')).toEqual(typeFiles);
  });
});
