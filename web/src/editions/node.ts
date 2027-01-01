// The NODE edition (story U0). Its route registry is derived from
// the one navigation registry (config/nav.ts) that already drives the
// router, the left rail and the mobile nav, plus the standalone
// routes (login, setup, public checkout), so the registry can
// never drift from the routes the node serves. Every route that
// exists on main is active here, byte-for-byte the same screens;
// the story ids are the migration packets that ported each page
// (router.tsx records them), with the public checkout registered
// under story N2 (PR 350) and the six Money Core pages re-homed
// under story N1, which re-proved them on the shared shell and
// registry without changing their screens. Story N3 re-homes the
// Merchants and Projects surfaces the same way (merchants, add
// merchant, projects, create project, API keys, webhooks and
// deliveries, built as F3/F4) and completes the project detail
// screen, which binds the single-project read those packets
// left unbound. Story N4 re-homes the Wallet balance and
// Conversions surfaces the same way (built as F5) and adds the
// Wallet registry screen, which binds the wallet registry's
// twelve routes (operator and merchant wallets, fee pulls and
// the registry audit) that no screen bound before. The project
// detail screen is registered in the navigation registry as a
// hidden non-nav page, reached from a Projects row rather than
// the rail. Story N5 builds the fiat-rails screen (the rails
// console binding the rail routes of src/api/fiat/), so that page
// is active from this story on. A page the navigation registry
// marks planned (merchant-view by DESIGN §2 D6) is registered here
// as planned too — the NAV-CLOSE packet closed the earlier
// derivation that forced every page to 'active' and so routed
// both to the placeholder page.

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
  merchants: 'N3',
  'add-merchant': 'N3',
  'merchant-view': 'F3',
  projects: 'N3',
  'create-project': 'N3',
  'project-detail': 'N3',
  'sweep-settings': 'F3',
  invoices: 'N1',
  'create-invoice': 'N1',
  transactions: 'N1',
  sweeps: 'N1',
  escrow: 'N1',
  watcher: 'N1',
  'wallet-balance': 'N4',
  conversions: 'N4',
  'wallet-registry': 'N4',
  'fiat-rails': 'N5',
  payouts: 'E8',
  'payout-detail': 'E8',
  'api-keys': 'N3',
  webhooks: 'N3',
  deliveries: 'N3',
  integrations: 'N6',
  channels: 'N7',
  'risk-operations': 'N8',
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
// The one non-nav page (project detail, in NON_NAV_PAGES) belongs
// to no nav group; its registry group is the Projects group whose
// list screen it is reached from.
GROUP_BY_PAGE.set('project-detail', 'Projects');
GROUP_BY_PAGE.set('payout-detail', 'Money');

const shellRoutes: RouteEntry[] = ALL_PAGES.map((p) => ({
  id: p.id,
  path: p.path,
  label: p.label,
  title: p.title,
  group: GROUP_BY_PAGE.get(p.id) ?? '',
  // The registry's own status, in the registry's own shape: a page
  // config/nav.ts marks planned is planned here (labelled in the
  // nav, never routed), exactly as the cloud registry writes its
  // planned entries by hand. The planned reason itself lives on
  // the PageDef (plannedReason), where the shell renders it.
  status: p.status === 'planned' ? 'planned' : 'active',
  story: STORY_BY_PAGE[p.id] ?? 'F0',
  layout: 'shell',
  ...(p.permission ? { permission: p.permission } : {}),
}));

// Project detail (story N3) needs no hand-written entry here: the
// fix round for audit D-A1 registered it in config/nav.ts as a
// hidden non-nav page (NON_NAV_PAGES), so it derives through
// shellRoutes from ALL_PAGES like every other shell page — same
// path (/projects/:id), same project read permission, group set
// above — and pageById('project-detail') resolves it for the
// Projects row that opens it. It is reached from that row, not
// from the rail, and no nav group carries it.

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
    // Story N2 re-proved both checkout surfaces (the public pay page
    // and the unified checkout, one route and one screen) on the
    // unified standard without changing the screen's behaviour.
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
  routes: [...shellRoutes, ...standaloneRoutes],
  navGroups: NAV_GROUPS,
  bottomNavIds: BOTTOM_NAV_IDS,
  pageById,
};
