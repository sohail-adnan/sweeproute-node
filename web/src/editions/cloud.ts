// The CLOUD edition (story U0). The cloud console's route set:
// the screens that exist in framework form are active — the console
// home (U0), the login (U1), story C1 operator screens, the C3
// screens (region switches and licence, whose Worker routes the MCP-C2 shadow port
// landed, plus the signed-config publish screen) and the story C6
// secret status screen, which binds the deployed Worker's
// credential-health route (ported by cloud PR 224, migration
// 0014) — the route the cloud login already proves the admin
// token against, the story C2 scoped keys screen, which binds
// the deployed Worker's operator-key routes (MCP-C2 port), the
// story C5 audit log screen, which binds the deployed Worker's
// audit-log route (its search box binds the U3 search port's
// shape, not yet deployed, and says so on the screen), and the
// story C4 deployments and policies screens, which bind the
// deployed Worker's factory-deployment and fee-policy routes.
// the C-AUTH Part 4 admin identities screen, which binds the
// deployed Worker's managed identity routes (issue, rotate,
// revoke behind the named-admin identity). Every C-story screen
// is now built and registered active; no
// C-story screen remains registered as planned. A future screen
// would be registered as a planned entry with its story id;
// planned entries are not routed and never point at a node
// screen. Inside the C3 screens, the two surfaces the Worker still
// has no admin read route for — the current published config and
// the licence state — stay planned on the screens themselves,
// which say so plainly instead of showing a state they cannot
// read. The account screens are story U1:
// login is active (it binds the cloud admin credential), and
// sign-up and forgot password are EXCLUDED with their reasons —
// the cloud's auth shape cannot serve them and they are never faked.

import type { NavGroup, PageDef } from '../config/nav';
import { text } from '../config/text';
import type { EditionConfigBase, RouteEntry } from './types';

function entry(
  id: string,
  path: string,
  label: string,
  title: string,
  group: string,
  status: RouteEntry['status'],
  story: string,
  layout: RouteEntry['layout'] = 'shell',
  parentId?: string,
): RouteEntry {
  return { id, path, label, title, group, status, story, layout, ...(parentId ? { parentId } : {}) };
}

// Story C3's screens, landed together (Gate 6 fix round: named
// here and placed into the route list in this order, below).
const regionsRoute = entry('regions', '/regions', 'Region switches', 'Region switches', 'Platform', 'active', 'C3');
const signedConfigRoute = entry('signed-config', '/signed-config', 'Signed config', 'Signed config', 'Platform', 'active', 'C3');
const licenceRoute = entry('licence', '/licence', 'Licence', 'Licence', 'Platform', 'active', 'C3');
// Story C6's screen: secret status by name and health state only.
const secretsRoute = entry('secrets', '/secrets', 'Secret status', 'Secret status', 'Platform', 'active', 'C6');
// Story C2's screen: scoped keys — list, issue (secret shown once)
// and revoke, bound to the deployed Worker's operator-key routes.
const keysRoute = entry('keys', '/keys', 'Scoped keys', 'Scoped keys', 'Platform', 'active', 'C2');
// C-AUTH Part 4's screen: managed admin identities — list, issue
// (token shown once), rotate (new token shown once) and revoke,
// bound to the deployed Worker's identity routes; the writes are
// named-admin only there.
const identitiesRoute = entry('identities', '/identities', text.cloudIdentities.title, text.cloudIdentities.title, 'Platform', 'active', 'C-AUTH-4');
// Story C5's screen: the audit log, binding the deployed Worker's
// GET /admin/audit-log; its search box binds the U3 search port's
// GET /admin/search shape, which is not yet in the deployed Worker
// surface and degrades to the Worker's own error on the screen.
const auditRoute = entry('audit', '/audit', 'Audit log', 'Audit log', 'Platform', 'active', 'C5');
// Story C1's screens: the operator list, create and detail routes,
// bound to the deployed Worker's operator routes.
const operatorsRoute = entry(
  'operators',
  '/operators',
  text.cloudOperators.list.title,
  text.cloudOperators.list.title,
  'Platform',
  'active',
  'C1',
);
const operatorCreateRoute = entry(
  'operator-create',
  '/operators/new',
  text.cloudOperators.create.form.title,
  text.cloudOperators.create.form.title,
  'Platform',
  'active',
  'C1',
  'shell',
  'operators',
);
const operatorDetailRoute = entry(
  'operator-detail',
  '/operators/:id',
  text.cloudOperators.detail.title,
  text.cloudOperators.detail.title,
  'Platform',
  'active',
  'C1',
  'shell',
  'operators',
);

const routes: RouteEntry[] = [
  entry('cloud-overview', '/', 'Overview', text.cloudConsole.title, 'Console', 'active', 'U0'),
  operatorsRoute,
  operatorCreateRoute,
  operatorDetailRoute,
  keysRoute,
  identitiesRoute,
  regionsRoute,
  signedConfigRoute,
  licenceRoute,
  entry('deployments', '/deployments', text.cloudDeployments.title, text.cloudDeployments.title, 'Platform', 'active', 'C4'),
  entry('policies', '/policies', text.cloudPolicies.title, text.cloudPolicies.title, 'Platform', 'active', 'C4'),
  auditRoute,
  secretsRoute,
  entry('login', '/login', text.standalone.login.title, text.standalone.login.title, 'Standalone', 'active', 'U1', 'standalone'),
  {
    id: 'signup',
    path: '/signup',
    label: 'Sign up',
    title: 'Sign up',
    group: 'Standalone',
    status: 'excluded',
    story: 'U1',
    layout: 'standalone',
    exclusion:
      'The cloud has no self-service accounts: admins are provisioned by a named admin in the console’s Admin identities screen (identities managed in the service, first identity bootstrapped by the platform operator), never self-registered.',
  },
  {
    id: 'forgot-password',
    path: '/forgot-password',
    label: text.standalone.forgotPassword.title,
    title: text.standalone.forgotPassword.title,
    group: 'Standalone',
    status: 'excluded',
    story: 'U1',
    layout: 'standalone',
    exclusion:
      'The cloud admin credential is a bearer token; there is no password to reset. A lost token is rotated by a named admin in the console’s Admin identities screen, or — for the break-glass machine credential — in the platform secret store by the platform operator.',
  },
];

function toPage(e: RouteEntry): PageDef {
  // Only shell routes reach the navigation; an excluded standalone
  // entry never does, and anything not active shows as planned.
  return {
    id: e.id,
    path: e.path,
    label: e.label,
    title: e.title,
    sub: '',
    status: e.status === 'active' ? 'active' : 'planned',
    ...(e.parentId ? { parentId: e.parentId } : {}),
  };
}

const navGroups: NavGroup[] = [
  {
    id: 'console',
    homeId: 'cloud-overview',
    label: 'Console',
    pages: routes.filter((e) => e.group === 'Console' && !e.parentId).map(toPage),
  },
  {
    id: 'platform',
    homeId: 'operators',
    label: 'Platform',
    pages: routes.filter((e) => e.group === 'Platform' && !e.parentId).map(toPage),
  },
];

const allPages = navGroups.flatMap((g) => g.pages);

export const cloudEditionConfig: EditionConfigBase = {
  name: 'cloud',
  title: 'SweepRoute cloud console',
  environmentLabel: 'Cloud console',
  apiBasePath: '/api',
  basename: '/admin',
  routes,
  navGroups,
  bottomNavIds: ['cloud-overview'],
  pageById: (id) => {
    const route = routes.find((r) => r.id === id);
    return route ? toPage(route) : allPages[0];
  },
};
