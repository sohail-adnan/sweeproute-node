import { describe, expect, it } from 'vitest';
import { ALL_PAGES, NAV_GROUPS } from '../config/nav';
import { cloudEdition, edition, nodeEdition, routeForPath } from './index';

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
    // Defect C-1: the node edition is served at its origin root,
    // so its router basename is React Router's default.
    expect(nodeEdition.basename).toBe('/');
    expect(nodeEdition.navGroups).toBe(NAV_GROUPS);
    expect(NAV_GROUPS.map(({ id, homeId }) => [id, homeId])).toEqual([
      ['overview', 'overview'],
      ['merchants', 'merchants'],
      ['projects', 'projects'],
      ['money', 'invoices'],
      ['connect', 'api-keys'],
      ['admin', 'users'],
      ['library', 'catalogue'],
    ]);
  });

  it('registers every dashboard page as a shell route with the registry status', () => {
    for (const p of ALL_PAGES) {
      const entry = nodeEdition.routes.find((r) => r.id === p.id);
      expect(entry, p.id).toBeDefined();
      expect(entry?.path).toBe(p.path);
      // The edition registry carries the navigation registry's own
      // status (NAV-CLOSE): a page config/nav.ts marks planned is
      // planned here, everything else is active.
      expect(entry?.status).toBe(p.status === 'planned' ? 'planned' : 'active');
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
    // Story U1: forgot password (request + complete) is an active
    // standalone route, and the account screens carry the U1 story.
    const forgot = nodeEdition.routes.find((r) => r.id === 'forgot-password');
    expect(forgot?.status).toBe('active');
    expect(forgot?.layout).toBe('standalone');
    expect(forgot?.path).toBe('/forgot-password');
    for (const id of ['login', 'setup', 'forgot-password']) {
      expect(nodeEdition.routes.find((r) => r.id === id)?.story).toBe('U1');
    }
    const catalogue = nodeEdition.routes.find((r) => r.id === 'catalogue');
    expect(catalogue?.status).toBe('active');
    expect(catalogue?.path).toBe('/catalogue');
  });

  it('registers the six Money Core pages under story N1', () => {
    // Story N1: invoices, create invoice, transactions, sweeps,
    // watcher and escrow were built as F2 and are re-homed on the
    // shared shell and registry under this story, which re-proves
    // them; the registry carries the re-homing story, as U1/U4/N2
    // do for their screens.
    for (const id of ['invoices', 'create-invoice', 'transactions', 'sweeps', 'watcher', 'escrow']) {
      const entry = nodeEdition.routes.find((r) => r.id === id);
      expect(entry?.status).toBe('active');
      expect(entry?.layout).toBe('shell');
      expect(entry?.story).toBe('N1');
    }
  });

  it('registers the Merchants and Projects pages under story N3', () => {
    // Story N3: merchants, add merchant, projects and create
    // project were built as F3, and API keys, webhooks and
    // deliveries as F4; N3 re-homes all seven on the shared shell
    // and registry and re-proves them, so the registry carries the
    // re-homing story, as U1/U4/N1/N2 do for their screens.
    for (const id of ['merchants', 'add-merchant', 'projects', 'create-project', 'api-keys', 'webhooks', 'deliveries']) {
      const entry = nodeEdition.routes.find((r) => r.id === id);
      expect(entry?.status).toBe('active');
      expect(entry?.layout).toBe('shell');
      expect(entry?.story).toBe('N3');
    }
    // Story N3 also completes the project detail screen: an active
    // shell route at /projects/:id, reached from a Projects row
    // rather than the rail, carrying the project read permission.
    const detail = nodeEdition.routes.find((r) => r.id === 'project-detail');
    expect(detail?.status).toBe('active');
    expect(detail?.layout).toBe('shell');
    expect(detail?.path).toBe('/projects/:id');
    expect(detail?.story).toBe('N3');
    expect(detail?.permission).toEqual({ resource: 'project', action: 'read' });
    // Fix round for audit D-A1: the detail route resolves through
    // the one registry the Projects page navigates by — pageById
    // returns its registered path — while no nav group carries it,
    // so the rail never renders it as an entry.
    expect(nodeEdition.pageById('project-detail').path).toBe('/projects/:id');
    expect(NAV_GROUPS.flatMap((g) => g.pages).some((p) => p.id === 'project-detail')).toBe(false);
  });

  it('registers the Wallet and conversions pages under story N4', () => {
    // Story N4: wallet balance and conversions were built as F5
    // and are re-homed on the shared shell and registry under this
    // story, which re-proves them; the wallet registry screen is
    // new in this story — an active shell route at /wallet-registry
    // carrying the fiat read permission its backend routes gate on.
    for (const id of ['wallet-balance', 'conversions', 'wallet-registry']) {
      const entry = nodeEdition.routes.find((r) => r.id === id);
      expect(entry?.status).toBe('active');
      expect(entry?.layout).toBe('shell');
      expect(entry?.story).toBe('N4');
    }
    const registry = nodeEdition.routes.find((r) => r.id === 'wallet-registry');
    expect(registry?.path).toBe('/wallet-registry');
    expect(registry?.permission).toEqual({ resource: 'fiat', action: 'read' });
    expect(nodeEdition.pageById('wallet-registry').path).toBe('/wallet-registry');
  });

  it('registers the PR 350 checkout page as an active payer surface', () => {
    const checkout = nodeEdition.routes.find((r) => r.id === 'checkout');
    expect(checkout).toBeDefined();
    expect(checkout?.path).toBe('/checkout/:id');
    expect(checkout?.status).toBe('active');
    expect(checkout?.layout).toBe('standalone');
    expect(checkout?.story).toBe('N2');
  });

  it('registers the Fiat rails page under story N5', () => {
    // Story N5: the fiat-rails screen is built (the rails console
    // binding the rail routes of src/api/fiat/), so the page is an
    // active shell route at /fiat-rails carrying the fiat read
    // permission its backend routes gate on, registered under
    // this story. Before N5 it was planned under F9; the pin
    // follows the subject at the same strength, exactly as the
    // NAV-CLOSE packet's pin did when the page became planned.
    const rails = nodeEdition.routes.find((r) => r.id === 'fiat-rails');
    expect(rails?.status).toBe('active');
    expect(rails?.layout).toBe('shell');
    expect(rails?.story).toBe('N5');
    expect(rails?.path).toBe('/fiat-rails');
    expect(rails?.permission).toEqual({ resource: 'fiat', action: 'read' });
    expect(nodeEdition.pageById('fiat-rails').path).toBe('/fiat-rails');
  });

  it('marks exactly the one screenless page planned, with no duplicate routes', () => {
    // NAV-CLOSE: merchant-view (DESIGN §2 D6, no page by design)
    // is planned — labelled in the nav, never routed — and keeps
    // its story id. Fiat-rails was the second planned page until
    // story N5 built its screen (see the N5 test above). Every
    // other route is active. This test previously pinned both
    // planned pages and was updated by the same packet that built
    // the fiat-rails screen.
    const planned = Object.fromEntries(
      nodeEdition.routes.filter((r) => r.status === 'planned').map((r) => [r.id, r.story]),
    );
    expect(planned).toEqual({ 'merchant-view': 'F3' });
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
    // Defect C-1: the cloud Worker's console mount is /admin, so
    // the cloud router is based there; without it every cloud URL
    // renders the router's default 404.
    expect(cloudEdition.basename).toBe('/admin');
  });

  it('has exactly fourteen active routes: its console home, the C1 screens, the C2 screen, the C-AUTH Part 4 screen, the C3 screens, the C4 screens, the C5 screen, the C6 screen and the U1 login', () => {
    const active = cloudEdition.routes.filter((r) => r.status === 'active');
    expect(active.map((r) => r.id)).toEqual([
      'cloud-overview',
      'operators',
      'operator-create',
      'operator-detail',
      'keys',
      'identities',
      'regions',
      'signed-config',
      'licence',
      'deployments',
      'policies',
      'audit',
      'secrets',
      'login',
    ]);
    expect(active[0].path).toBe('/');
    expect(active[0].story).toBe('U0');
    // Story C1: the operator list, create and detail screens are
    // active shell routes — their Worker routes exist.
    for (const [index, path] of [
      [1, '/operators'],
      [2, '/operators/new'],
      [3, '/operators/:id'],
    ] as const) {
      expect(active[index].path).toBe(path);
      expect(active[index].story).toBe('C1');
      expect(active[index].layout).toBe('shell');
    }
    // Story C2: scoped keys is an active shell route — its
    // operator-key routes exist on the deployed Worker (MCP-C2).
    expect(active[4].path).toBe('/keys');
    expect(active[4].story).toBe('C2');
    expect(active[4].layout).toBe('shell');
    // C-AUTH Part 4: admin identities is an active shell route —
    // its managed identity routes exist on the deployed Worker.
    expect(active[5].path).toBe('/identities');
    expect(active[5].story).toBe('C-AUTH-4');
    expect(active[5].layout).toBe('shell');
    // Story C3: region switches, signed config and licence are
    // active shell routes — their Worker routes exist (MCP-C2).
    for (const [index, path] of [
      [6, '/regions'],
      [7, '/signed-config'],
      [8, '/licence'],
    ] as const) {
      expect(active[index].path).toBe(path);
      expect(active[index].story).toBe('C3');
      expect(active[index].layout).toBe('shell');
    }
    // Story C4: deployments and policies are active shell routes,
    // binding the deployed admin Worker endpoints.
    expect(active[9].path).toBe('/deployments');
    expect(active[9].story).toBe('C4');
    expect(active[9].layout).toBe('shell');
    expect(active[10].path).toBe('/policies');
    expect(active[10].story).toBe('C4');
    expect(active[10].layout).toBe('shell');
    // Story C5: the audit log is an active shell route — its
    // list route exists on the deployed Worker; the search route
    // it also binds is the U3 port's shape, not yet deployed.
    expect(active[11].path).toBe('/audit');
    expect(active[11].story).toBe('C5');
    expect(active[11].layout).toBe('shell');
    // Story C6: secret status is an active shell route — its
    // credential-health route exists on the deployed Worker
    // (ported by cloud PR 224, migration 0014; the route the
    // cloud login proves the admin token against).
    expect(active[12].path).toBe('/secrets');
    expect(active[12].story).toBe('C6');
    expect(active[12].layout).toBe('shell');
    expect(active[13].path).toBe('/login');
    expect(active[13].story).toBe('U1');
    expect(active[13].layout).toBe('standalone');
  });

  it('registers no C-story screen as planned: every C-story screen is built and active', () => {
    const planned = Object.fromEntries(
      cloudEdition.routes.filter((r) => r.status === 'planned').map((r) => [r.id, r.story]),
    );
    expect(planned).toEqual({});
    for (const [id, story] of [
      ['operators', 'C1'],
      ['deployments', 'C4'],
      ['policies', 'C4'],
    ] as const) {
      const route = cloudEdition.routes.find((entry) => entry.id === id);
      expect(route?.status).toBe('active');
      expect(route?.story).toBe(story);
      expect(route?.layout).toBe('shell');
    }
  });

  it('excludes sign-up and forgot password with their reasons (story U1)', () => {
    const excluded = cloudEdition.routes.filter((r) => r.status === 'excluded');
    expect(excluded.map((r) => r.id)).toEqual(['signup', 'forgot-password']);
    for (const entry of excluded) {
      expect(entry.story).toBe('U1');
      expect(entry.exclusion).toBeTruthy();
    }
    expect(excluded[0].exclusion).toMatch(/no self-service accounts/);
    expect(excluded[1].exclusion).toMatch(/no password to reset/);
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
    expect(pages.filter((p) => p.status === 'planned').map((p) => p.id)).toEqual([]);
    // Story C1 adds the operators list as an active nav entry (the
    // create and detail screens are routed but not nav entries),
    // story C3's three screens are active nav entries, story C6
    // adds secret status as an active nav entry, story C2
    // adds scoped keys as an active nav entry, and C-AUTH Part 4
    // adds admin identities as an active nav entry.
    expect(pages.filter((p) => p.status === 'active').map((p) => p.id)).toEqual([
      'cloud-overview',
      'operators',
      'keys',
      'identities',
      'regions',
      'signed-config',
      'licence',
      'deployments',
      'policies',
      'audit',
      'secrets',
    ]);
    expect(cloudEdition.bottomNavIds).toEqual(['cloud-overview']);
    expect(cloudEdition.pageById('secrets').path).toBe('/secrets');
    expect(cloudEdition.pageById('deployments').path).toBe('/deployments');
    expect(cloudEdition.pageById('policies').path).toBe('/policies');
    expect(pages.some((p) => p.id === 'operator-create')).toBe(false);
    expect(pages.some((p) => p.id === 'operator-detail')).toBe(false);
    expect(cloudEdition.pageById('operator-detail').path).toBe('/operators/:id');
    expect(cloudEdition.navGroups.map(({ id, homeId }) => [id, homeId])).toEqual([
      ['console', 'cloud-overview'],
      ['platform', 'operators'],
    ]);
    expect(cloudEdition.routes.find((route) => route.id === 'operator-create')?.parentId).toBe(
      'operators',
    );
    expect(cloudEdition.routes.find((route) => route.id === 'operator-detail')?.parentId).toBe(
      'operators',
    );
    expect(cloudEdition.routes.some((route) => route.group === 'Screen')).toBe(false);
  });
});

describe('edition selection', () => {
  it('resolves every active shell route into one section with a routed active home', () => {
    for (const ed of [nodeEdition, cloudEdition]) {
      for (const route of ed.routes) {
        if (route.status !== 'active' || route.layout !== 'shell') continue;
        expect(routeForPath(ed, route.path)?.id, `${ed.name} path ${route.path}`).toBe(route.id);
        const sections = ed.sections.filter((section) =>
          section.pages.some((page) => page.id === route.id),
        );
        expect(sections, `${ed.name} route ${route.id}`).toHaveLength(1);
        const home = ed.routes.find((candidate) => candidate.id === sections[0].homeId);
        expect(home, `${ed.name} home ${sections[0].homeId}`).toBeDefined();
        expect(home?.status).toBe('active');
        expect(home?.layout).toBe('shell');
      }

      for (const route of ed.routes.filter((candidate) => candidate.parentId)) {
        const parent = ed.routes.find((candidate) => candidate.id === route.parentId);
        expect(parent, `${ed.name} parent of ${route.id}`).toBeDefined();
        expect(parent?.status).toBe('active');
        expect(parent?.layout).toBe('shell');
      }

      for (const section of ed.sections) {
        const home = ed.routes.find((route) => route.id === section.homeId);
        expect(home?.status, `${ed.name} section ${section.id}`).not.toBe('planned');
        expect(home?.status, `${ed.name} section ${section.id}`).not.toBe('excluded');
      }
    }
  });

  it('defaults to the node edition when VITE_EDITION is unset', () => {
    expect(edition.name).toBe('node');
    expect(edition).toBe(nodeEdition);
  });
});
