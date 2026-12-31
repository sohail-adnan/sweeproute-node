import type { ReactNode } from 'react';
import { createBrowserRouter, type RouteObject } from 'react-router-dom';
import { CloudRequireSession } from './components/shell/cloud-require-session';
import { RequireSession } from './components/shell/require-session';
import { edition, type RouteEntry } from './editions';
import { CheckoutPage } from './layouts/checkout-page';
import { DashboardShell } from './layouts/dashboard-shell';
import { PlaceholderPage } from './pages/placeholder-page';
import { screenElement } from './routes';

// The route table is built from the active edition's route registry
// (src/editions/, story U0): only routes the edition marks active are
// registered, each edition registers only its own routes, and a
// planned route is never routed at another edition's screen. The
// screen elements come from the registrations in src/routes/ (packet
// REG-SPLIT): one file per screen, loaded by the folder's index, so
// adding a screen edits no shared file. A route whose id has no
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

const standaloneRoutes: RouteObject[] = edition.routes
  .filter((r) => r.layout === 'standalone' && r.status === 'active' && screenElement(r.id))
  .map((r) => ({
    path: r.path,
    element: <CheckoutPage>{screenElement(r.id)}</CheckoutPage>,
  }));

export const router = createBrowserRouter([shellRoute, ...standaloneRoutes]);
