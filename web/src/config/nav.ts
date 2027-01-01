// THE navigation registry (DESIGN section 4): nav groups -> pages, with
// the titles and subtitles the pages render. It reproduces the NAV and
// PAGES tables of the retired web/app.js exactly — same groups, same
// order, same wording — and drives the router, the left rail, the
// mobile bottom nav and the menu sheet from this one source.

export interface NavPermission {
  resource: string;
  action: string;
}

export interface PageDef {
  id: string;
  path: string;
  label: string;
  title: string;
  sub: string;
  /** Casbin (resource, action) required to show this entry in navigation.
   *  Presentation only — derived from GET /api/rbac/me; API enforces. */
  permission?: NavPermission;
  /** Set by an edition registry (story U0) or planned entry: a 'planned' page is
   *  named in the navigation but has no route yet, so the shell
   *  renders it as a labelled entry, never as a link. */
  status?: 'active' | 'planned';
  /** A hidden page is registered for pageById resolution only: it
   *  lives in NON_NAV_PAGES, outside every nav group, so the rail,
   *  the bottom nav and the menu sheet never render it. It is a
   *  real routed screen reached from another screen (a list row),
   *  not from the navigation. */
  hidden?: boolean;
  /** Why a planned entry remains unimplemented (DESIGN §2 D6). */
  plannedReason?: string;
  /** The parent list for a routed child page. */
  parentId?: string;
}

export interface NavGroup {
  id: string;
  homeId: string;
  label: string;
  pages: PageDef[];
}

function page(
  id: string,
  path: string,
  label: string,
  title: string,
  sub: string,
  permission?: NavPermission,
  extra?: Pick<PageDef, 'status' | 'plannedReason' | 'hidden' | 'parentId'>,
): PageDef {
  return { id, path, label, title, sub, ...(permission ? { permission } : {}), ...extra };
}

function perm(resource: string, action: string): NavPermission {
  return { resource, action };
}

const riskOperationsPage: PageDef = {
  id: 'risk-operations',
  path: '/risk-operations',
  label: 'Risk & operations',
  title: 'Risk and operations',
  sub: 'Blacklist monitor, payment funnel, off-ramp oversight and collector proposals.',
  permission: perm('blacklist', 'read'),
  status: 'active',
};

export function hasNavPermission(
  granted: readonly NavPermission[] | undefined,
  required?: NavPermission,
): boolean {
  if (!required) return true;
  if (!granted) return false;
  return granted.some((p) => p.resource === required.resource && p.action === required.action);
}

export function projectPermissions(available: boolean, granted?: readonly NavPermission[]) {
  return {
    canRead: available && hasNavPermission(granted, perm('project', 'read')),
    canCreate: available && hasNavPermission(granted, perm('project', 'create')),
  };
}

export const NAV_GROUPS: NavGroup[] = [
  {
    id: 'overview',
    homeId: 'overview',
    label: 'Overview',
    pages: [
      page('overview', '/', 'Overview', 'Overview', 'Merchants, projects, invoices, sweeps and commission. This node does not hold customer money.', perm('dashboard', 'read')),
      // Packet F4 records one path change: the Health page cannot
      // live at /health — that path is the node's public health API
      // route, registered ahead of the SPA fallback, so a browser
      // navigation there answers JSON and the page would never
      // render. The page keeps its id, label, title and subtitle;
      // only its URL moves to a path the fallback can serve. The
      // page's data read stays GET /health, unchanged.
      page('health', '/node-health', 'Health', 'Health', 'Is this node well?', perm('collector', 'read')),
      page('alerts', '/alerts', 'Alerts', 'Alerts', 'Problems that need you.', perm('collector', 'read')),
      page('backup', '/backup', 'Backup', 'Backup', 'Can this node be restored?', perm('collector', 'read')),
      page('cloud', '/cloud', 'Cloud link', 'Cloud link', 'Operator control only. No money, no merchant data.', perm('collector', 'read')),
      // Story N8 builds the risk and operations screen (the
      // blacklist monitor, the analytics funnel with its live
      // events feed, the operator off-ramp oversight, the
      // platform collector Safe proposal and unified checkout
      // creation), so the entry is a normal active page from
      // this story on. Its navigation permission is the
      // blacklist read the monitor's own routes enforce.
      riskOperationsPage,
    ],
  },
  {
    id: 'merchants',
    homeId: 'merchants',
    label: 'Merchants',
    pages: [
      page('merchants', '/merchants', 'All merchants', 'Merchants', 'Add, check and safely remove merchants.', perm('merchant', 'create')),
      page('add-merchant', '/add-merchant', 'Add merchant', 'Add merchant', 'Their wallet, their money. You take your markup on each payment.', perm('merchant', 'create')),
      page(
        'merchant-view',
        '/merchant-view',
        'Merchant view (planned)',
        'Merchant view',
        'Planned. Common screens already resolve with merchant scope.',
        undefined,
        {
          status: 'planned',
          plannedReason:
            'DESIGN §2 D6: The merchant home is the common screens (overview, projects, invoices, wallet) resolving with merchant scope; a separate merchant-view screen would duplicate them.',
        },
      ),
    ],
  },
  {
    id: 'projects',
    homeId: 'projects',
    label: 'Projects',
    pages: [
      page('projects', '/projects', 'All projects', 'Projects', 'One project per merchant store.', perm('project', 'read')),
      page('create-project', '/create-project', 'Create project', 'Create project', 'Wallet, webhook, fee payer and your markup.', perm('project', 'create')),
      page('sweep-settings', '/sweep-settings', 'Sweep settings', 'Sweep settings', 'When paid deposits move on.', perm('sweep', 'read')),
    ],
  },
  {
    id: 'money',
    homeId: 'invoices',
    label: 'Money',
    pages: [
      page('invoices', '/invoices', 'Invoices', 'Invoices', 'Deposit address and QR code for each order.', perm('invoice', 'read')),
      page('create-invoice', '/create-invoice', 'Create invoice', 'Create invoice', 'Exact amount, fresh address, clear split.', perm('invoice', 'create')),
      page('transactions', '/transactions', 'Transactions', 'Transactions', 'Every payment and its three-way split.', perm('invoice', 'read')),
      page('sweeps', '/sweeps', 'Sweeps', 'Sweeps', 'Paid deposits sent to merchant, operator and platform.', perm('sweep', 'read')),
      page('escrow', '/escrow', 'Escrow', 'Escrow', 'Blocked payouts stay claimable by the old wallet.', perm('dashboard', 'read')),
      page('watcher', '/watcher', 'Watcher', 'Watcher', 'Payments seen and confirmed on each network.', perm('dashboard', 'read')),
      page('wallet-balance', '/wallet-balance', 'Wallet balance', 'Wallet balance', 'Your contract wallet balances and one-click conversion to your bank.', perm('wallet', 'read')),
      page('conversions', '/conversions', 'Conversions', 'Conversions', 'One-click conversions to your bank account, stage by stage.', perm('payout', 'read')),
      page('wallet-registry', '/wallet-registry', 'Wallet registry', 'Wallet registry', 'Every registered wallet, its fee-pull allowance, the fee pulls and the registry audit.', perm('fiat', 'read')),
      // Added by PR 318 (Fiat rails) as a planned entry; story N5
      // builds the screen (the rails console: region switches,
      // UPI accounts and invoices, and one panel per rail family),
      // so the entry is a normal active page from this story on.
      page(
        'fiat-rails',
        '/fiat-rails',
        'Fiat rails',
        'Fiat rails',
        'Bank QR rails: register, build, claim, confirm.',
        perm('fiat', 'read'),
      ),
      page(
        'payouts',
        '/payouts',
        'Payouts',
        'Payouts',
        'Testnet-only payout lifecycle with maker-checker approval and one-time code.',
        perm('payout', 'read'),
      ),
    ],
  },
  {
    id: 'connect',
    homeId: 'api-keys',
    label: 'Connect',
    pages: [
      page('api-keys', '/api-keys', 'API keys', 'API keys', 'Shown once, stored as a fingerprint only.', perm('api_key', 'read')),
      page('webhooks', '/webhooks', 'Webhooks', 'Webhooks', 'Paid messages to the merchant system.', perm('project', 'read')),
      page('deliveries', '/deliveries', 'Deliveries', 'Deliveries', 'Did the merchant system get the message?', perm('project', 'read')),
      // Story N6 builds the integrations screen (one bound
      // section per integration: Whop with its payout target,
      // Shopify, the card on-ramp, the on-ramp embed session
      // reads, the smart bridge and remote patch), so the entry
      // is a normal active page from this story on.
      page('integrations', '/integrations', 'Integrations', 'Integrations', 'Whop, Shopify, the card on-ramp, the smart bridge and remote patch.', perm('whop', 'read')),
      // Story N7 builds the channels screen (the per-merchant
      // Gmail panel and the email outbox viewer; the outbox
      // read API is built first in the same story because no
      // route existed), so the entry is a normal active page
      // from this story on.
      page('channels', '/channels', 'Channels', 'Channels', 'Per-merchant Gmail bank alerts and the email outbox.', perm('fiat', 'read')),
    ],
  },
  {
    id: 'admin',
    homeId: 'users',
    label: 'Admin',
    pages: [
      page('users', '/users', 'Users', 'Users', 'Who can sign in, and with what role.', perm('user', 'read')),
      page('permissions', '/permissions', 'Permissions', 'Permissions', 'Roles, Casbin policies, and who can do what.', perm('policy', 'read')),
      page('security', '/security', 'Security', 'Security', 'Password and two-factor sign in.', perm('dashboard', 'read')),
      page('secret-manager', '/secret-manager', 'Secrets', 'Secrets', 'Encrypted secret entries. Masked by default; reveal requires admin permission and a one-time code.', perm('secret_rotation', 'read')),
      page('settings', '/settings', 'Settings', 'Settings', 'This node, its fee and its theme.', perm('remote_patch', 'read')),
    ],
  },
  {
    // The component catalogue (story F0) was an active routed
    // screen in no nav group — reachable only by typing the
    // address. The NAV-CLOSE packet joins it to the navigation
    // under the group its edition registry entry already names
    // ('Library' in editions/node.ts).
    id: 'library',
    homeId: 'catalogue',
    label: 'Library',
    pages: [
      page(
        'catalogue',
        '/catalogue',
        'Component catalogue',
        'Component catalogue',
        'Every standard part of the component library, rendered once here. A part is not standard until it appears on this page (DESIGN rule 3).',
        perm('dashboard', 'read'),
      ),
    ],
  },
];

// Pages that are registered but are not navigation entries
// (story N3, fix round for audit D-A1): each is a real routed
// screen reached from a row on another screen, never from the
// rail, so it lives outside NAV_GROUPS — the shell renders only
// NAV_GROUPS — while pageById still resolves it from the one
// registry, exactly as it resolves the rail pages. Before this
// list existed, the Projects row built the detail path as a
// hard-coded literal that duplicated the registered path and
// could drift from it silently.
export const NON_NAV_PAGES: PageDef[] = [
  page(
    'project-detail',
    '/projects/:id',
    'Project detail',
    'Project detail',
    'One merchant store, exactly as this node holds it.',
    perm('project', 'read'),
    { hidden: true, parentId: 'projects' },
  ),
  page(
    'payout-detail',
    '/payouts/:id',
    'Payout detail',
    'Payout detail',
    'Served payout record and maker-checker lifecycle.',
    perm('payout', 'read'),
    { hidden: true, parentId: 'payouts' },
  ),
];

export const ALL_PAGES: PageDef[] = [...NAV_GROUPS.flatMap((g) => g.pages), ...NON_NAV_PAGES];

export function pageById(id: string): PageDef {
  return ALL_PAGES.find((p) => p.id === id) ?? ALL_PAGES[0];
}

/** The four fixed entries of the mobile bottom nav (the fifth is Menu). */
export const BOTTOM_NAV_IDS = ['overview', 'merchants', 'invoices', 'api-keys'] as const;
