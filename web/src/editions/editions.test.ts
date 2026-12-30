import { describe, expect, it } from 'vitest';
import { ALL_PAGES, NAV_GROUPS } from '../config/nav';
import { cloudEdition } from './cloud';
import { edition } from './index';
import { nodeEdition } from './node';

// Story U0: one codebase, two editions. These tests pin the edition
// contract — the node edition registers exactly the routes that
// exist on main (the public checkout from PR 350 included), and the
// cloud edition registers only its own routes: its console home is
// active, the C-story screens are planned with their story ids, and
// no cloud route points at a node screen.
describe('node edition', () => {
  it('declares the node identity and the shared API base', () => {
    expect(nodeEdition.name).toBe('node');
    expect(nodeEdition.title).toBe('SweepRoute operator node');
    expect(nodeEdition.environmentLabel).toBe('Operator node');
    expect(nodeEdition.apiBasePath).toBe('/api');
    expect(nodeEdition.navGroups).toBe(NAV_GROUPS);
  });

  it('registers every existing dashboard page as an active shell route', () => {
    for (const p of ALL_PAGES) {
      const entry = nodeEdition.routes.find((r) => r.id === p.id);
      expect(entry, p.id).toBeDefined();
      expect(entry?.path).toBe(p.path);
      expect(entry?.status).toBe('active');
      expect(entry?.layout).toBe('shell');
      expect(entry?.story).toMatch(/^[A-Z]\d$/);
    }
  });

  it('registers login, setup and the catalogue as active routes', () => {
    for (const id of ['login', 'setup']) {
      const entry = nodeEdition.routes.find((r) => r.id === id);
      expect(entry?.status).toBe('active');
      expect(entry?.layout).toBe('standalone');
    }
    const catalogue = nodeEdition.routes.find((r) => r.id === 'catalogue');
    expect(catalogue?.status).toBe('active');
    expect(catalogue?.path).toBe('/catalogue');
  });

  it('registers the PR 350 checkout page as an active payer surface', () => {
    const checkout = nodeEdition.routes.find((r) => r.id === 'checkout');
    expect(checkout).toBeDefined();
    expect(checkout?.path).toBe('/checkout/:id');
    expect(checkout?.status).toBe('active');
    expect(checkout?.layout).toBe('standalone');
    expect(checkout?.story).toBe('N2');
  });

  it('has no planned or duplicate routes', () => {
    expect(nodeEdition.routes.every((r) => r.status === 'active')).toBe(true);
    const ids = nodeEdition.routes.map((r) => r.id);
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe('cloud edition', () => {
  it('declares the cloud identity and the shared API base', () => {
    expect(cloudEdition.name).toBe('cloud');
    expect(cloudEdition.title).toBe('SweepRoute cloud console');
    expect(cloudEdition.environmentLabel).toBe('Cloud console');
    expect(cloudEdition.apiBasePath).toBe('/api');
  });

  it('has exactly one active route: its own console home', () => {
    const active = cloudEdition.routes.filter((r) => r.status === 'active');
    expect(active).toHaveLength(1);
    expect(active[0].id).toBe('cloud-overview');
    expect(active[0].path).toBe('/');
    expect(active[0].story).toBe('U0');
  });

  it('registers the C-story screens as planned, each with its story id', () => {
    const planned = Object.fromEntries(
      cloudEdition.routes.filter((r) => r.status === 'planned').map((r) => [r.id, r.story]),
    );
    expect(planned).toEqual({
      operators: 'C1',
      keys: 'C2',
      regions: 'C3',
      licence: 'C3',
      deployments: 'C4',
      policies: 'C4',
      audit: 'C5',
      secrets: 'C6',
      login: 'U1',
    });
  });

  it('never registers a node screen', () => {
    const nodePaths = new Set(ALL_PAGES.map((p) => p.path));
    for (const r of cloudEdition.routes) {
      if (r.path === '/') continue;
      expect(nodePaths.has(r.path), r.id).toBe(false);
    }
    const nodeIds = new Set(ALL_PAGES.map((p) => p.id));
    for (const r of cloudEdition.routes) {
      expect(nodeIds.has(r.id), r.id).toBe(false);
    }
  });

  it('shows the planned screens in its navigation as planned entries', () => {
    const pages = cloudEdition.navGroups.flatMap((g) => g.pages);
    expect(pages.find((p) => p.id === 'cloud-overview')?.status).toBe('active');
    expect(pages.filter((p) => p.status === 'planned').map((p) => p.id)).toEqual([
      'operators',
      'keys',
      'regions',
      'licence',
      'deployments',
      'policies',
      'audit',
      'secrets',
    ]);
    expect(cloudEdition.bottomNavIds).toEqual(['cloud-overview']);
    expect(cloudEdition.pageById('secrets').path).toBe('/secrets');
  });
});

describe('edition selection', () => {
  it('defaults to the node edition when VITE_EDITION is unset', () => {
    expect(edition.name).toBe('node');
    expect(edition).toBe(nodeEdition);
  });
});
