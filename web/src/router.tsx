import { Suspense, lazy, type ReactNode } from 'react';
import { createBrowserRouter, type RouteObject } from 'react-router-dom';
import { CloudRequireSession } from './components/shell/cloud-require-session';
import { RequireSession } from './components/shell/require-session';
import { edition, type RouteEntry } from './editions';
import { CheckoutPage } from './layouts/checkout-page';
import { DashboardShell } from './layouts/dashboard-shell';
import { AlertsPage } from './pages/alerts-page';
import { ApiKeysPage } from './pages/api-keys-page';
import { BackupPage } from './pages/backup-page';
import { CataloguePage } from './pages/catalogue-page';
import { PublicCheckoutPage } from './pages/checkout-page';
import { CloudHomePage } from './pages/cloud-home-page';
import { CloudLoginPage } from './pages/cloud-login-page';
import { CloudPage } from './pages/cloud-page';
import { ForgotPasswordPage } from './pages/forgot-password-page';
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
import { text } from './config/text';

const SecretsPage = lazy(() =>
  import('./pages/secrets-page').then((m) => ({ default: m.SecretsPage })),
);

const PermissionsPage = lazy(() =>
  import('./pages/permissions-page').then((m) => ({ default: m.PermissionsPage })),
);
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
  permissions: (
    <Suspense fallback={<div className="p-6 text-muted">Loading permissions...</div>}>
      <PermissionsPage />
    </Suspense>
  ),
  security: <SecurityPage />,
  'secret-manager': (
    <Suspense fallback={<p className="text-muted">{text.common.loading}</p>}>
      <SecretsPage />
    </Suspense>
  ),
  settings: <SettingsPage />,
};

// The standalone (outside-the-shell) screens that exist in framework
// form, by registry id. Node: login and setup (packet F1), the
// public checkout (story N2, PR 350) and forgot password (story
// U1). Cloud: its login screen (story U1) binds the admin
// credential; sign-up and forgot password are excluded in the cloud
// registry with their reasons, so they have no entry here.
const STANDALONE_PAGES: Record<string, ReactNode> =
  edition.name === 'cloud'
    ? {
        login: <CloudLoginPage />,
      }
    : {
        login: <LoginPage />,
        setup: <SetupPage />,
        'forgot-password': <ForgotPasswordPage />,
        checkout: <PublicCheckoutPage />,
      };

function shellElement(entry: RouteEntry): ReactNode {
  if (edition.name === 'cloud') {
    // The cloud edition's only active shell route tonight is its
    // console home; the C-story screens register as they land.
    return <CloudHomePage />;
  }
  if (entry.id === 'overview') return <OverviewPage />;
  if (entry.id === 'catalogue') return <CataloguePage />;
  return PORTED_PAGES[entry.id] ?? <PlaceholderPage title={entry.title} sub={edition.pageById(entry.id).sub} />;
}

// The route table is built from the active edition's route registry
// (src/editions/, story U0): only routes the edition marks active are
// registered, each edition registers only its own routes, and a
// planned route is never routed at another edition's screen. On the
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
  .filter((r) => r.layout === 'standalone' && r.status === 'active' && STANDALONE_PAGES[r.id])
  .map((r) => ({
    path: r.path,
    element: <CheckoutPage>{STANDALONE_PAGES[r.id]}</CheckoutPage>,
  }));

export const router = createBrowserRouter([shellRoute, ...standaloneRoutes]);
