// THE navigation registry (DESIGN section 4): nav groups -> pages, with
// the titles and subtitles the pages render. It reproduces the NAV and
// PAGES tables of the retired web/app.js exactly — same groups, same
// order, same wording — and drives the router, the left rail, the
// mobile bottom nav and the menu sheet from this one source.

export interface PageDef {
  id: string;
  path: string;
  label: string;
  title: string;
  sub: string;
  /** Set by an edition registry (story U0): a 'planned' page is
   *  named in the navigation but has no route yet, so the shell
   *  renders it as a labelled entry, never as a link. Node pages
   *  leave this unset — every node page is routed. */
  status?: 'active' | 'planned';
}

export interface NavGroup {
  label: string;
  pages: PageDef[];
}

function page(id: string, path: string, label: string, title: string, sub: string): PageDef {
  return { id, path, label, title, sub };
}

export const NAV_GROUPS: NavGroup[] = [
  {
    label: 'Overview',
    pages: [
      page('overview', '/', 'Overview', 'Overview', 'Merchants, projects, invoices, sweeps and commission. This node does not hold customer money.'),
      // Packet F4 records one path change: the Health page cannot
      // live at /health — that path is the node's public health API
      // route, registered ahead of the SPA fallback, so a browser
      // navigation there answers JSON and the page would never
      // render. The page keeps its id, label, title and subtitle;
      // only its URL moves to a path the fallback can serve. The
      // page's data read stays GET /health, unchanged.
      page('health', '/node-health', 'Health', 'Health', 'Is this node well?'),
      page('alerts', '/alerts', 'Alerts', 'Alerts', 'Problems that need you.'),
      page('backup', '/backup', 'Backup', 'Backup', 'Can this node be restored?'),
      page('cloud', '/cloud', 'Cloud link', 'Cloud link', 'Operator control only. No money, no merchant data.'),
    ],
  },
  {
    label: 'Merchants',
    pages: [
      page('merchants', '/merchants', 'All merchants', 'Merchants', 'Add, check and safely remove merchants.'),
      page('add-merchant', '/add-merchant', 'Add merchant', 'Add merchant', 'Their wallet, their money. You take your markup on each payment.'),
      page('merchant-view', '/merchant-view', 'Merchant view (planned)', 'Merchant view', 'Planned. Isolation is not proven yet.'),
    ],
  },
  {
    label: 'Projects',
    pages: [
      page('projects', '/projects', 'All projects', 'Projects', 'One project per merchant store.'),
      page('create-project', '/create-project', 'Create project', 'Create project', 'Wallet, webhook, fee payer and your markup.'),
      page('sweep-settings', '/sweep-settings', 'Sweep settings', 'Sweep settings', 'When paid deposits move on.'),
    ],
  },
  {
    label: 'Money',
    pages: [
      page('invoices', '/invoices', 'Invoices', 'Invoices', 'Deposit address and QR code for each order.'),
      page('create-invoice', '/create-invoice', 'Create invoice', 'Create invoice', 'Exact amount, fresh address, clear split.'),
      page('transactions', '/transactions', 'Transactions', 'Transactions', 'Every payment and its three-way split.'),
      page('sweeps', '/sweeps', 'Sweeps', 'Sweeps', 'Paid deposits sent to merchant, operator and platform.'),
      page('escrow', '/escrow', 'Escrow', 'Escrow', 'Blocked payouts stay claimable by the old wallet.'),
      page('watcher', '/watcher', 'Watcher', 'Watcher', 'Payments seen and confirmed on each network.'),
      page('wallet-balance', '/wallet-balance', 'Wallet balance', 'Wallet balance', 'Your contract wallet balances and one-click conversion to your bank.'),
      page('conversions', '/conversions', 'Conversions', 'Conversions', 'One-click conversions to your bank account, stage by stage.'),
      // Added by PR 318 (Fiat rails). Title/subtitle wording is
      // reconciled against the merged page in migration packet F9.
      page('fiat-rails', '/fiat-rails', 'Fiat rails', 'Fiat rails', 'Bank QR rails: register, build, claim, confirm.'),
    ],
  },
  {
    label: 'Connect',
    pages: [
      page('api-keys', '/api-keys', 'API keys', 'API keys', 'Shown once, stored as a fingerprint only.'),
      page('webhooks', '/webhooks', 'Webhooks', 'Webhooks', 'Paid messages to the merchant system.'),
      page('deliveries', '/deliveries', 'Deliveries', 'Deliveries', 'Did the merchant system get the message?'),
    ],
  },
  {
    label: 'Admin',
    pages: [
      page('users', '/users', 'Users', 'Users', 'Who can sign in, and with what role.'),
      page('permissions', '/permissions', 'Permissions', 'Permissions', 'Roles, Casbin policies, and who can do what.'),
      page('security', '/security', 'Security', 'Security', 'Password and two-factor sign in.'),
      page('secret-manager', '/secret-manager', 'Secrets', 'Secrets', 'Encrypted secret entries. Masked by default; reveal requires admin permission and a one-time code.'),
      page('settings', '/settings', 'Settings', 'Settings', 'This node, its fee and its theme.'),
    ],
  },
];

export const ALL_PAGES: PageDef[] = NAV_GROUPS.flatMap((g) => g.pages);

export function pageById(id: string): PageDef {
  return ALL_PAGES.find((p) => p.id === id) ?? ALL_PAGES[0];
}

/** The four fixed entries of the mobile bottom nav (the fifth is Menu). */
export const BOTTOM_NAV_IDS = ['overview', 'merchants', 'invoices', 'api-keys'] as const;
