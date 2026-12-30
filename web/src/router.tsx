import type { ReactNode } from 'react';
import { createBrowserRouter } from 'react-router-dom';
import { RequireSession } from './components/shell/require-session';
import { CheckoutPage } from './layouts/checkout-page';
import { DashboardShell } from './layouts/dashboard-shell';
import { ALL_PAGES } from './config/nav';
import { text } from './config/text';
import { AlertsPage } from './pages/alerts-page';
import { ApiKeysPage } from './pages/api-keys-page';
import { BackupPage } from './pages/backup-page';
import { CataloguePage } from './pages/catalogue-page';
import { CloudPage } from './pages/cloud-page';
import { ConversionsPage } from './pages/conversions-page';
import { CreateInvoicePage } from './pages/create-invoice-page';
import { DeliveriesPage } from './pages/deliveries-page';
import { EscrowPage } from './pages/escrow-page';
import { HealthPage } from './pages/health-page';
import { InvoicesPage } from './pages/invoices-page';
import { LoginPage } from './pages/login-page';
import { MerchantFormPage } from './pages/merchant-form-page';
import { MerchantsPage } from './pages/merchants-page';
import { OverviewPage } from './pages/overview-page';
import { PlaceholderPage } from './pages/placeholder-page';
import { ProjectsPage } from './pages/projects-page';
import { SecurityPage } from './pages/security-page';
import { SettingsPage } from './pages/settings-page';
import { SetupPage } from './pages/setup-page';
import { SweepSettingsPage } from './pages/sweep-settings-page';
import { SweepsPage } from './pages/sweeps-page';
import { TransactionsPage } from './pages/transactions-page';
import { UsersPage } from './pages/users-page';
import { WalletBalancePage } from './pages/wallet-balance-page';
import { WatcherPage } from './pages/watcher-page';
import { WebhooksPage } from './pages/webhooks-page';

// Pages ported by packets F2 (Money core), F3 (Merchants and
// Projects), F4 (Overview remainders, Connect and Admin) and F5
// (off-ramp: Wallet balance and Conversions) render real content;
// the rest keep the honest placeholder until their packet lands.
// Merchant view is not in this map: it stays the planned
// placeholder, gated on the tenant-isolation proof
// (MIGRATION section 3.7).
const PORTED_PAGES: Record<string, ReactNode> = {
  invoices: <InvoicesPage />,
  'create-invoice': <CreateInvoicePage />,
  transactions: <TransactionsPage />,
  sweeps: <SweepsPage />,
  escrow: <EscrowPage />,
  watcher: <WatcherPage />,
  'wallet-balance': <WalletBalancePage />,
  conversions: <ConversionsPage />,
  merchants: <MerchantsPage />,
  'add-merchant': <MerchantFormPage pageId="add-merchant" />,
  'create-project': <MerchantFormPage pageId="create-project" />,
  projects: <ProjectsPage />,
  'sweep-settings': <SweepSettingsPage />,
  health: <HealthPage />,
  alerts: <AlertsPage />,
  backup: <BackupPage />,
  cloud: <CloudPage />,
  'api-keys': <ApiKeysPage />,
  webhooks: <WebhooksPage />,
  deliveries: <DeliveriesPage />,
  users: <UsersPage />,
  security: <SecurityPage />,
  settings: <SettingsPage />,
};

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
        element: PORTED_PAGES[p.id] ?? <PlaceholderPage title={p.title} sub={p.sub} />,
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
