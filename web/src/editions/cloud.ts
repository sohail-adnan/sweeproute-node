// The CLOUD edition (story U0). The cloud console's route set:
// only the screens that already exist in framework form are active —
// tonight that is the console home inside the shared shell. The
// C-story screens (operators, scoped keys, deployments, policies,
// region switches, licence, secret status, audit) are registered as
// planned entries with their story ids; they are not routed and
// never point at a node screen. The account screens are story U1:
// login is active (it binds the cloud admin credential), and
// sign-up and forgot password are EXCLUDED with their reasons —
// the cloud's auth shape cannot serve them and they are never faked.

import type { NavGroup, PageDef } from '../config/nav';
import { text } from '../config/text';
import type { EditionConfig, RouteEntry } from './types';

function entry(
  id: string,
  path: string,
  label: string,
  title: string,
  group: string,
  status: RouteEntry['status'],
  story: string,
  layout: RouteEntry['layout'] = 'shell',
): RouteEntry {
  return { id, path, label, title, group, status, story, layout };
}

const routes: RouteEntry[] = [
  entry('cloud-overview', '/', 'Overview', text.cloudConsole.title, 'Console', 'active', 'U0'),
  entry('operators', '/operators', 'Operators', 'Operators', 'Platform', 'planned', 'C1'),
  entry('keys', '/keys', 'Scoped keys', 'Scoped keys', 'Platform', 'planned', 'C2'),
  entry('regions', '/regions', 'Region switches', 'Region switches', 'Platform', 'planned', 'C3'),
  entry('licence', '/licence', 'Licence', 'Licence', 'Platform', 'planned', 'C3'),
  entry('deployments', '/deployments', 'Deployments', 'Deployments', 'Platform', 'planned', 'C4'),
  entry('policies', '/policies', 'Policies', 'Policies', 'Platform', 'planned', 'C4'),
  entry('audit', '/audit', 'Audit log', 'Audit log', 'Platform', 'planned', 'C5'),
  entry('secrets', '/secrets', 'Secret status', 'Secret status', 'Platform', 'planned', 'C6'),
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
      'The cloud has no self-service accounts: admins are provisioned by the platform operator in the Worker admin identity list (a platform secret), never self-registered.',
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
      'The cloud admin credential is a bearer token held in the platform secret store; there is no password to reset. A lost token is rotated in the platform secret store by the platform operator.',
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
  };
}

const navGroups: NavGroup[] = [
  { label: 'Console', pages: routes.filter((e) => e.group === 'Console').map(toPage) },
  { label: 'Platform', pages: routes.filter((e) => e.group === 'Platform').map(toPage) },
];

const allPages = navGroups.flatMap((g) => g.pages);

export const cloudEdition: EditionConfig = {
  name: 'cloud',
  title: 'SweepRoute cloud console',
  environmentLabel: 'Cloud console',
  apiBasePath: '/api',
  routes,
  navGroups,
  bottomNavIds: ['cloud-overview'],
  pageById: (id) => allPages.find((p) => p.id === id) ?? allPages[0],
};
