import type { ReactNode } from 'react';
import { createBrowserRouter, type RouteObject } from 'react-router-dom';
import { CloudRequireSession } from './components/shell/cloud-require-session';
import { RequireSession } from './components/shell/require-session';
import { edition, type RouteEntry } from './editions';
import { CheckoutPage } from './layouts/checkout-page';
import { DashboardShell } from './layouts/dashboard-shell';
import { PlaceholderPage } from './pages/placeholder-page';
import { screenElement } from './routes';
import { registration as checkout } from './routes/checkout';
import { registration as cloudLogin } from './routes/cloud-login';
import { registration as forgotPassword } from './routes/forgot-password';
import { registration as login } from './routes/login';
import { registration as setup } from './routes/setup';

// The route table is built from the active edition's route registry
// (src/editions/, story U0): only routes the edition marks active are
// registered, each edition registers only its own routes, and a
// planned route is never routed at another edition's screen. The
// screen elements come from the registrations in src/routes/ (packet
// REG-SPLIT): one file per screen, loaded by the folder's index, so
// adding a screen edits no shared file. Merchant view is not among
// the registrations: it stays the planned placeholder, gated on the
// tenant-isolation proof (MIGRATION section 3.7), per DESIGN section
// 2 D6. A route whose id has no
// registration (today the two planned placeholders, merchant view and
// fiat rails) renders the honest placeholder, exactly as before the
// split; the screens ported by packets F1 to F5 and stories U1, U2
// and U4 render real content through their registrations. On the
// node edition this reproduces the previous table exactly — the
// registry is derived from config/nav.ts, Overview is the index
// page, and standalone routes (login, setup, public checkout) use
// the CheckoutPage layout. The shell sits behind the boot gate
// (RequireSession) on the node edition: the retired shell showed
// Setup or Login before the dashboard, and the gate keeps that
// order. The cloud edition's shell sits behind its own gate
// (CloudRequireSession, story U1): the in-memory admin token is
// the cloud session, and without it the visitor is sent to the
// cloud login screen with the intended page attached.
function shellElement(entry: RouteEntry): ReactNode {
  return (
    screenElement(entry.id) ?? (
      <PlaceholderPage title={entry.title} sub={edition.pageById(entry.id).sub} />
    )
  );
}

const shellRoutes = edition.routes.filter((r) => r.layout === 'shell' && r.status === 'active');
const homeEntry = shellRoutes.find((r) => r.path === '/') ?? shellRoutes[0];

const shellRoute: RouteObject = {
  path: '/',
  element:
    edition.name === 'cloud' ? (
      <CloudRequireSession>
        <DashboardShell />
      </CloudRequireSession>
    ) : (
      <RequireSession>
        <DashboardShell />
      </RequireSession>
    ),
  children: [
    ...(homeEntry ? [{ index: true, element: shellElement(homeEntry) }] : []),
    ...shellRoutes
      .filter((r) => r !== homeEntry)
      .map((r) => ({
        path: r.path.replace(/^\//, ''),
        element: shellElement(r),
      })),
  ],
};

// The standalone screens resolve from their registration files,
// split by edition exactly as the table was before the split: the
// two editions share the login id, so the map is built per edition
// and a standalone route exists only when its registration is
// present in this map.
const STANDALONE_PAGES: Record<string, ReactNode> =
  edition.name === 'cloud'
    ? {
        [cloudLogin.id]: cloudLogin.element,
      }
    : {
        [login.id]: login.element,
        [setup.id]: setup.element,
        [forgotPassword.id]: forgotPassword.element,
        [checkout.id]: checkout.element,
      };

const standaloneRoutes: RouteObject[] = edition.routes
  .filter((r) => r.layout === 'standalone' && r.status === 'active' && STANDALONE_PAGES[r.id])
  .map((r) => ({
    path: r.path,
    element: <CheckoutPage>{STANDALONE_PAGES[r.id]}</CheckoutPage>,
  }));

// Defect WA-1: React Router's catch-all route (path '*') for any
// unmatched path — a bare /checkout with no payment id, /signup on
// the node edition, or any mistyped address — rendering the designed
// NotFound screen instead of the router's raw default error page.
// It is appended to the standalone routes, so it sits at the top
// level of the route table alongside them (never inside the shell
// layout, whose session gate would swallow it) and is spread into
// the pinned createBrowserRouter call below unchanged: that call's
// exact text is pinned by tests/uiux_operator_gate.rs, so the
// catch-all joins through this array rather than by editing the
// call's array literal.
standaloneRoutes.push({
  path: '*',
  element: <CheckoutPage>{screenElement('not-found')}</CheckoutPage>,
});

// The edition's basename is the mount the build is served under
// (defect C-1): '/' on the node edition — React Router's default,
// so the node router behaves exactly as before — and '/admin' on
// the cloud edition, whose Worker serves the console under that
// prefix. React Router strips the basename when matching and adds
// it to every Link, Navigate and useNavigate target, so in-app
// paths stay basename-free everywhere else.
export const router = createBrowserRouter([shellRoute, ...standaloneRoutes], {
  basename: edition.basename,
});
