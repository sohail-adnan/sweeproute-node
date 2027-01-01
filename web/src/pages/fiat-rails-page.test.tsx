import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { FiatRailsPage } from './fiat-rails-page';

// Fiat rails console (story N5): the screen binds the rail routes
// of src/api/fiat/ and renders what they serve, exactly as served.
// The pinned behaviours: the region switches render read-only
// from GET /api/fiat/regions (state and source as served, no edit
// control); a UPI invoice in fee_owed renders held and owed and
// never as confirmed, while a confirmed invoice renders its served
// fee state; a KHQR claim renders the claimed state (a claim is
// never a confirmation) and a confirm renders the served confirmed
// state with its confirmation source; the SEPA statement match
// renders the node's confirmed list and review queue; merchant
// scope hides the operator-only claim form and posts confirms to
// the merchant routes.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

const REGIONS = {
  regions: [
    { region: 'upi', enabled: true, source: 'cloud' },
    { region: 'spei', enabled: false, source: 'cloud' },
    { region: 'khqr', enabled: true, source: 'local' },
  ],
};

const INFO = {
  rails: [{ rail: 'khqr', feeReality: 'Bakong settles at the bank rate.' }],
  claimSource: 'payer claim',
  confirmationSource: 'operator confirmation',
  automaticConfirmation: false,
};

const PROJECTS = {
  projects: [
    {
      id: 'p1',
      name: 'Acme Store',
      recipientAddress: '0x4444444444444444444444444444444444444444',
      feePayerMode: 'merchant_absorbs',
      webhookUrl: 'https://merchant.example/webhook',
      operatorFeeBps: 200,
      disabledAt: null,
    },
  ],
};

const ACCOUNTS = {
  railAccounts: [
    {
      id: 'acct-1',
      projectId: null,
      accountScope: 'operator',
      rail: 'upi',
      vpa: 'operator@okhdfcbank',
      payeeName: 'Operator Name',
      verificationStatus: 'verified',
      verificationMethod: 'operator_attestation',
      verifiedBy: 'operator@sweeproute.test',
      verifiedAt: '2026-12-30T00:00:00Z',
      createdAt: '2026-12-30T00:00:00Z',
    },
  ],
};

const FEE_OWED_INVOICE = {
  id: 'inv-owed',
  projectId: null,
  accountScope: 'operator',
  externalRef: 'order-owed',
  rail: 'upi',
  amountFiatMinor: 50000,
  currency: 'INR',
  amountUsdMicros: 6000000,
  payeeName: 'Operator Name',
  payeeVpa: 'operator@okhdfcbank',
  txnRef: 'SR-OWED',
  status: 'fee_owed',
  confirmationState:
    "The payment arrived in the account owner's bank account, but the platform fee could not be collected yet, so this invoice is not confirmed. Confirmation completes once the fee pull succeeds.",
  upiPayload: null,
  payerUtr: 'UTR123',
  confirmationMethod: null,
  confirmedBy: null,
  confirmedAt: null,
  createdAt: '2026-12-30T00:00:00Z',
};

const CONFIRMED_INVOICE = {
  ...FEE_OWED_INVOICE,
  id: 'inv-done',
  externalRef: 'order-done',
  txnRef: 'SR-DONE',
  status: 'operator_confirmed',
  confirmationState:
    'The operator confirmed receipt in his own bank account. This was a manual confirmation, recorded with actor and time.',
  confirmationMethod: 'operator_manual_bank_app',
  confirmedBy: 'operator@sweeproute.test',
  confirmedAt: '2026-12-30T01:00:00Z',
};

function mockGets() {
  get.mockImplementation((path: string) => {
    if (path === '/api/rbac/me')
      return Promise.resolve({
        role: 'operator_admin',
        permissions: [
          { resource: 'project', action: 'read' },
          { resource: 'project', action: 'create' },
        ],
      });
    if (path === '/api/fiat/regions') return Promise.resolve(REGIONS);
    if (path === '/api/projects') return Promise.resolve(PROJECTS);
    if (path === '/api/fiat/rail-accounts') return Promise.resolve(ACCOUNTS);
    if (path === '/api/fiat/invoices') return Promise.resolve({ invoices: [FEE_OWED_INVOICE, CONFIRMED_INVOICE] });
    if (path === '/api/fiat/invoices/inv-owed') return Promise.resolve(FEE_OWED_INVOICE);
    if (path === '/api/fiat/exchange/info')
      return Promise.resolve({
        environments: ['sandbox', 'test-fixtures'],
        liveEnvironment: false,
        liveSandbox: 'parked: no exchange client is configured in this test',
        clientConfigured: false,
      });
    if (path === '/api/fiat/fx/info')
      return Promise.resolve({
        providers: [
          { name: 'ecb', attribution: 'Reference rates published by the European Central Bank.', keyRequired: false },
          { name: 'frankfurter', attribution: 'Rates served by the Frankfurter API.', keyRequired: false },
        ],
      });
    if (path.endsWith('/info')) return Promise.resolve(INFO);
    return Promise.reject(new Error('unmocked GET ' + path));
  });
}

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <FiatRailsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function panel(title: string): HTMLElement {
  const section = screen.getByText(title).closest('section');
  if (!section) throw new Error('no panel for ' + title);
  return section as HTMLElement;
}

beforeEach(() => {
  vi.clearAllMocks();
  mockGets();
  post.mockResolvedValue({});
});

describe('Fiat rails console (story N5)', () => {
  it('creates a unified checkout for a selected project using the served response', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/projects/p1/checkout/unified') {
        return Promise.resolve({
          id: 'uni-1',
          projectId: 'p1',
          paymentId: 'pay-1',
          fiatInvoiceId: 'fiat-1',
          status: 'open',
          closedVia: null,
          closedBy: null,
          closedAt: null,
          checkoutLink: '/api/checkout/unified/uni-1',
          qrPayload: '/api/checkout/unified/uni-1',
          createdAt: '2027-01-01T00:00:00Z',
        });
      }
      return Promise.resolve({});
    });
    renderPage();
    const checkout = panel('Unified checkout');
    fireEvent.change(await within(checkout).findByLabelText('Payment identifier'), { target: { value: 'pay-1' } });
    fireEvent.change(within(checkout).getByLabelText('Fiat invoice identifier'), { target: { value: 'fiat-1' } });
    fireEvent.click(within(checkout).getByRole('button', { name: 'Create unified checkout' }));
    expect(await within(checkout).findByText(/Checkout uni-1 · open/)).toBeInTheDocument();
    expect(post).toHaveBeenCalledWith('/api/projects/p1/checkout/unified', {
      paymentId: 'pay-1',
      fiatInvoiceId: 'fiat-1',
    });
  });

  it('shows the region switches read-only, exactly as the signed-config read serves them', async () => {
    renderPage();
    const regions = panel('Region switches');
    await within(regions).findByText('upi');
    expect(within(regions).getByText(/On · Decided by: cloud/)).toBeTruthy();
    expect(within(regions).getByText(/Off · Decided by: cloud/)).toBeTruthy();
    expect(within(regions).getByText(/On · Decided by: local/)).toBeTruthy();
    // Display only: no edit control of any kind in the panel.
    expect(within(regions).queryByRole('button')).toBeNull();
    expect(within(regions).queryByRole('checkbox')).toBeNull();
    expect(within(regions).queryByRole('textbox')).toBeNull();
    expect(within(regions).queryByRole('combobox')).toBeNull();
  });

  it('states the fee rule and the Family B gating state as the backend has it', async () => {
    renderPage();
    expect(await screen.findByText(/no invoice confirms unless that fee pull has been recorded/)).toBeTruthy();
    expect(screen.getByText(/their confirm actions are not fee-gated/)).toBeTruthy();
  });

  it('renders a fee_owed invoice as held and owed, never as confirmed, and a confirmed invoice as served', async () => {
    renderPage();
    const upi = panel('UPI invoices');
    await within(upi).findByText(/order-owed/);
    const owedBlock = within(upi).getByText(/order-owed/).closest('div')?.parentElement?.parentElement?.parentElement;
    if (!owedBlock) throw new Error('no invoice block');
    expect(within(owedBlock as HTMLElement).getByText('Status: fee_owed')).toBeTruthy();
    expect(
      within(owedBlock as HTMLElement).getByText(/Held in fee_owed: the payment arrived, but the platform fee pull could not be collected yet/),
    ).toBeTruthy();
    expect(within(owedBlock as HTMLElement).queryByText('Confirmed as served.')).toBeNull();
    const doneBlock = within(upi).getByText(/order-done/).closest('div')?.parentElement?.parentElement?.parentElement;
    if (!doneBlock) throw new Error('no invoice block');
    expect(within(doneBlock as HTMLElement).getByText('Status: operator_confirmed')).toBeTruthy();
    expect(within(doneBlock as HTMLElement).getByText('Confirmed as served.')).toBeTruthy();
    expect(within(doneBlock as HTMLElement).queryByText(/Held in fee_owed/)).toBeNull();
  });

  it('renders a served fee_owed rail payment as held through the shared payment view', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/fiat/khqr/payments/inv-9/confirm') {
        return Promise.resolve({
          invoiceId: 'inv-9',
          rail: 'khqr',
          merchantId: null,
          accountScope: 'operator',
          amountMinor: 1200,
          currency: 'USD',
          fxRateRef: null,
          state: 'fee_owed',
          confirmationSource: null,
        });
      }
      return Promise.resolve({});
    });
    renderPage();
    const khqr = panel('KHQR (Cambodia)');
    await within(khqr).findByText(/Fee reality/);
    const confirmForms = within(khqr).getAllByLabelText('Invoice identifier');
    fireEvent.change(confirmForms[confirmForms.length - 1], { target: { value: 'inv-9' } });
    fireEvent.click(within(khqr).getByRole('button', { name: 'Confirm payment' }));
    await within(khqr).findByText(/Held in fee_owed: the payment arrived, but the platform fee could not be collected yet, so this payment is not confirmed and not settled/);
    expect(within(khqr).queryByText(/Confirmed as served/)).toBeNull();
  });

  it('records a KHQR claim as a claim and confirms with the served confirmation source', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/fiat/khqr/payments/inv-9/claim') {
        return Promise.resolve({
          invoiceId: 'inv-9',
          rail: 'khqr',
          merchantId: null,
          accountScope: 'operator',
          amountMinor: 1200,
          currency: 'USD',
          fxRateRef: null,
          state: 'claimed',
          confirmationSource: 'payer claim',
        });
      }
      if (path === '/api/fiat/khqr/payments/inv-9/confirm') {
        return Promise.resolve({
          invoiceId: 'inv-9',
          rail: 'khqr',
          merchantId: null,
          accountScope: 'operator',
          amountMinor: 1200,
          currency: 'USD',
          fxRateRef: null,
          state: 'confirmed',
          confirmationSource: 'operator confirmation',
        });
      }
      return Promise.resolve({});
    });
    renderPage();
    const khqr = panel('KHQR (Cambodia)');
    await within(khqr).findByText(/Fee reality/);
    const invoiceInputs = within(khqr).getAllByLabelText('Invoice identifier');
    // Claim form is the second invoice field (build is first).
    fireEvent.change(invoiceInputs[1], { target: { value: 'inv-9' } });
    fireEvent.change(within(khqr).getByLabelText('Payer reference'), { target: { value: 'REF-1' } });
    fireEvent.click(within(khqr).getByRole('button', { name: 'Record claim' }));
    await within(khqr).findByText('State: claimed');
    expect(post).toHaveBeenCalledWith('/api/fiat/khqr/payments/inv-9/claim', { payerReference: 'REF-1' });
    expect(within(khqr).queryByText('State: confirmed')).toBeNull();

    const confirmInputs = within(khqr).getAllByLabelText('Invoice identifier');
    fireEvent.change(confirmInputs[confirmInputs.length - 1], { target: { value: 'inv-9' } });
    fireEvent.click(within(khqr).getByRole('button', { name: 'Confirm payment' }));
    await within(khqr).findByText('State: confirmed');
    expect(within(khqr).getByText(/Confirmation source: operator confirmation/)).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/fiat/khqr/payments/inv-9/confirm', {});
  });

  it('matches a SEPA statement and renders the confirmed list and the review queue as served', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/fiat/sepa/statements/match') {
        return Promise.resolve({
          confirmed: [
            {
              invoiceId: 'inv-7',
              merchantId: null,
              amountMinor: 4200,
              currency: 'EUR',
              fxRateRef: null,
              confirmationSource: 'bank statement match',
            },
          ],
          reviewQueue: [{ reason: 'amount differs from the expected invoice' }],
        });
      }
      return Promise.resolve({});
    });
    renderPage();
    const sepa = panel('SEPA (euro area)');
    await within(sepa).findByText(/Fee reality/);
    fireEvent.change(within(sepa).getByLabelText('Statement XML'), { target: { value: '<Document/>' } });
    fireEvent.change(within(sepa).getByLabelText('Expected invoice'), { target: { value: 'inv-7' } });
    fireEvent.change(within(sepa).getByLabelText('Expected amount (minor units)'), { target: { value: '4200' } });
    fireEvent.click(within(sepa).getByRole('button', { name: 'Match statement' }));
    await within(sepa).findByText(/Confirmed invoice inv-7 · 4200 EUR \(minor units\) · source bank statement match/);
    expect(within(sepa).getByText(/Needs review: amount differs from the expected invoice/)).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/fiat/sepa/statements/match', {
      xml: '<Document/>',
      kind: 'camt053',
      expectations: [{ invoiceId: 'inv-7', amountMinor: 4200 }],
    });
  });

  it('hides the operator-only claim form in merchant scope and confirms through the merchant route', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/fiat/merchant/khqr/payments/inv-4/confirm') {
        return Promise.resolve({
          invoiceId: 'inv-4',
          rail: 'khqr',
          merchantId: 'm-1',
          accountScope: 'merchant',
          amountMinor: 900,
          currency: 'USD',
          fxRateRef: null,
          state: 'confirmed',
          confirmationSource: 'operator confirmation',
        });
      }
      return Promise.resolve({});
    });
    renderPage();
    fireEvent.change(screen.getByLabelText('Scope'), { target: { value: 'merchant' } });
    const khqr = panel('KHQR (Cambodia)');
    await within(khqr).findByText(/Fee reality/);
    expect(within(khqr).queryByRole('button', { name: 'Record claim' })).toBeNull();
    const invoiceInputs = within(khqr).getAllByLabelText('Invoice identifier');
    fireEvent.change(invoiceInputs[invoiceInputs.length - 1], { target: { value: 'inv-4' } });
    fireEvent.click(within(khqr).getByRole('button', { name: 'Confirm payment' }));
    await within(khqr).findByText('State: confirmed');
    expect(post).toHaveBeenCalledWith('/api/fiat/merchant/khqr/payments/inv-4/confirm', {});
  });

  it('registers a SPEI account through the operator route with the handler body', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/fiat/spei/accounts') {
        return Promise.resolve({ rail: 'spei', clabe: '012345678901234567', verification: 'unverified' });
      }
      return Promise.resolve({});
    });
    renderPage();
    const spei = panel('SPEI (Mexico)');
    await within(spei).findByText(/Fee reality/);
    fireEvent.change(within(spei).getByLabelText('CLABE'), { target: { value: '012345678901234567' } });
    fireEvent.change(within(spei).getByLabelText('Beneficiary name'), { target: { value: 'Operator Name' } });
    fireEvent.click(within(spei).getByRole('button', { name: 'Register account' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/fiat/spei/accounts', {
        clabe: '012345678901234567',
        beneficiaryName: 'Operator Name',
      }),
    );
  });
});
