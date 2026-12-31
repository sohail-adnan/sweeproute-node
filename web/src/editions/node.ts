// The NODE edition (story U0). Its route registry is derived from
// the one navigation registry (config/nav.ts) that already drives the
// router, the left rail and the mobile nav, plus the standalone
// routes (login, setup, public checkout) and the component catalogue,
// so the registry can never drift from the routes the node serves.
// Every route that exists on main is active here, byte-for-byte the
// same screens; the story ids are the migration packets that ported
// each page (router.tsx records them), with the public checkout
// registered under story N2 (PR 350).

import { ALL_PAGES, BOTTOM_NAV_IDS, NAV_GROUPS, pageById } from '../config/nav';
import { text } from '../config/text';
import type { EditionConfig, RouteEntry } from './types';

const STORY_BY_PAGE: Record<string, string> = {
  overview: 'F0',
  catalogue: 'F0',
  health: 'F4',
  alerts: 'F4',
  backup: 'F4',
  cloud: 'F4',
  merchants: 'F3',
  'add-merchant': 'F3',
  'merchant-view': 'F3',
  projects: 'F3',
  'create-project': 'F3',
  'sweep-settings': 'F3',
  invoices: 'F2',
  'create-invoice': 'F2',
  transactions: 'F2',
  sweeps: 'F2',
  escrow: 'F2',
  watcher: 'F2',
  'wallet-balance': 'F5',
  conversions: 'F5',
  'fiat-rails': 'F9',
  'api-keys': 'F4',
  webhooks: 'F4',
  deliveries: 'F4',
  users: 'F4',
  permissions: 'U4',
  security: 'F4',
  'secret-manager': 'U2',
  settings: 'F4',
};

const GROUP_BY_PAGE = new Map<string, string>();
for (const group of NAV_GROUPS) {
  for (const p of group.pages) GROUP_BY_PAGE.set(p.id, group.label);
}

const shellRoutes: RouteEntry[] = ALL_PAGES.map((p) => ({
  id: p.id,
  path: p.path,
  label: p.label,
  title: p.title,
  group: GROUP_BY_PAGE.get(p.id) ?? '',
  status: 'active',
  story: STORY_BY_PAGE[p.id] ?? 'F0',
  layout: 'shell',
  ...(p.permission ? { permission: p.permission } : {}),
}));

const catalogueRoute: RouteEntry = {
  id: 'catalogue',
  path: '/catalogue',
  label: text.catalogue.title,
  title: text.catalogue.title,
  group: 'Library',
  status: 'active',
  story: 'F0',
  layout: 'shell',
};

const standaloneRoutes: RouteEntry[] = [
  {
    id: 'login',
    path: '/login',
    label: text.standalone.login.title,
    title: text.standalone.login.title,
    group: 'Standalone',
    status: 'active',
    story: 'U1',
    layout: 'standalone',
  },
  {
    // Sign up in the node edition is the setup screen: the first
    // account is created there, and later accounts are created by
    // an admin on the Users screen (story U1 names the mapping;
    // the screen itself is unchanged from F1).
    id: 'setup',
    path: '/setup',
    label: text.standalone.setup.title,
    title: text.standalone.setup.title,
    group: 'Standalone',
    status: 'active',
    story: 'U1',
    layout: 'standalone',
  },
  {
    id: 'forgot-password',
    path: '/forgot-password',
    label: text.standalone.forgotPassword.title,
    title: text.standalone.forgotPassword.title,
    group: 'Standalone',
    status: 'active',
    story: 'U1',
    layout: 'standalone',
  },
  {
    // The public checkout page merged in PR 350 (story N2): an
    // active payer surface, registered exactly as it exists on main.
    id: 'checkout',
    path: '/checkout/:id',
    label: text.standalone.checkout.title,
    title: text.standalone.checkout.title,
    group: 'Standalone',
    status: 'active',
    story: 'N2',
    layout: 'standalone',
  },
];

export const nodeEdition: EditionConfig = {
  name: 'node',
  title: 'SweepRoute operator node',
  environmentLabel: text.brand.sub,
  apiBasePath: '/api',
  routes: [...shellRoutes, catalogueRoute, ...standaloneRoutes],
  navGroups: NAV_GROUPS,
  bottomNavIds: BOTTOM_NAV_IDS,
  pageById,
};
