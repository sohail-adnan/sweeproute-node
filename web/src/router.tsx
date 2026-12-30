import { createBrowserRouter } from 'react-router-dom';
import { CheckoutPage } from './layouts/checkout-page';
import { DashboardShell } from './layouts/dashboard-shell';
import { ALL_PAGES } from './config/nav';
import { text } from './config/text';
import { CataloguePage } from './pages/catalogue-page';
import { OverviewPage } from './pages/overview-page';
import { PlaceholderPage } from './pages/placeholder-page';

// The route table is built from the one navigation registry
// (config/nav.ts). Pages whose port packet has not landed render the
// honest placeholder; Overview is a real page from the scaffold on.
// Standalone routes (login, setup, public checkout) use the
// CheckoutPage layout and are ported by packets F1 and F6.
export const router = createBrowserRouter([
  {
    path: '/',
    element: <DashboardShell />,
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
        <PlaceholderPage title={text.standalone.login.title} sub={text.standalone.login.sub} />
      </CheckoutPage>
    ),
  },
  {
    path: '/setup',
    element: (
      <CheckoutPage>
        <PlaceholderPage title={text.standalone.setup.title} sub={text.standalone.setup.sub} />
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
