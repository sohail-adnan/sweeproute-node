import { createBrowserRouter } from 'react-router-dom';
import { RequireSession } from './components/shell/require-session';
import { CheckoutPage } from './layouts/checkout-page';
import { DashboardShell } from './layouts/dashboard-shell';
import { ALL_PAGES } from './config/nav';
import { text } from './config/text';
import { CataloguePage } from './pages/catalogue-page';
import { LoginPage } from './pages/login-page';
import { OverviewPage } from './pages/overview-page';
import { PlaceholderPage } from './pages/placeholder-page';
import { SetupPage } from './pages/setup-page';

// The route table is built from the one navigation registry
// (config/nav.ts). Pages whose port packet has not landed render the
// honest placeholder; Overview is a real page from the scaffold on.
// The shell sits behind the boot gate (RequireSession): the retired
// shell showed Setup or Login before the dashboard, and the gate
// keeps that order. Standalone routes (login, setup, public checkout)
// use the CheckoutPage layout; login and setup were ported by packet
// F1, the public checkout is ported by F6.
export const router = createBrowserRouter([
  {
    path: '/',
    element: (
      <RequireSession>
        <DashboardShell />
      </RequireSession>
    ),
    children: [
      { index: true, element: <OverviewPage /> },
      { path: 'catalogue', element: <CataloguePage /> },
      ...ALL_PAGES.filter((p) => p.id !== 'overview').map((p) => ({
        path: p.path.replace(/^\//, ''),
        element: <PlaceholderPage title={p.title} sub={p.sub} />,
      })),
    ],
  },
  {
    path: '/login',
    element: (
      <CheckoutPage>
        <LoginPage />
      </CheckoutPage>
    ),
  },
  {
    path: '/setup',
    element: (
      <CheckoutPage>
        <SetupPage />
      </CheckoutPage>
    ),
  },
  {
    path: '/checkout/:id',
    element: (
      <CheckoutPage>
        <PlaceholderPage title={text.standalone.checkout.title} sub={text.standalone.checkout.sub} />
      </CheckoutPage>
    ),
  },
]);
