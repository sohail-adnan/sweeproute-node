import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import type { Payment, UnifiedCheckout } from '../lib/api/types';
import { PublicCheckoutPage } from './checkout-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

function makePayment(overrides: Partial<Payment> = {}): Payment {
  return {
    id: 'pay-1',
    projectId: 'proj-1',
    chainId: 84532,
    tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
    tokenSymbol: 'USDC',
    tokenDecimals: 6,
    depositAddress: '0x2222222222222222222222222222222222222222',
    orderId: 'ord-101',
    baseAmount: '10000000',
    expectedAmount: '10000000',
    receivedAmount: '2500000',
    remainingAmount: '7500000',
    netAmount: '8700000',
    operatorFee: '200000',
    platformFee: '1100000',
    feePayerMode: 'merchant_absorbs',
    status: 'pending',
    confirmations: 2,
    expiresAt: new Date(Date.now() + 10 * 60 * 1000).toISOString(),
    ...overrides,
  };
}

function makeUnified(overrides: Partial<UnifiedCheckout> = {}): UnifiedCheckout {
  return {
    id: 'uni-1',
    projectId: 'proj-1',
    paymentId: 'pay-1',
    fiatInvoiceId: 'fiat-1',
    status: 'open',
    closedVia: null,
    closedBy: null,
    closedAt: null,
    checkoutLink: '/api/checkout/unified/uni-1',
    qrPayload: '/api/checkout/unified/uni-1',
    createdAt: new Date().toISOString(),
    options: [
      { rail: 'crypto', tokenSymbol: 'USDC', chainId: 84532, expectedAmount: '10000000' },
      { rail: 'fiat', currency: 'INR', amountFiatMinor: 85000 },
    ],
    ...overrides,
  };
}

function renderCheckout(id = 'pay-1') {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/checkout/' + id]}>
        <Routes>
          <Route path="/checkout/:id" element={<PublicCheckoutPage />} />
          <Route path="/" element={<p>Dashboard</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe('PublicCheckoutPage', () => {
  it('renders a payable crypto checkout with QR, split rail, ledger fields, and countdown', async () => {
    const payment = makePayment();
    get.mockImplementation((path: string) => {
      if (path.startsWith('/api/checkout/unified/')) {
        return Promise.reject(new ApiError('not found', 404));
      }
      if (path === '/api/checkout/pay-1') {
        return Promise.resolve({ payment });
      }
      return Promise.reject(new Error('unexpected path ' + path));
    });

    const { container } = renderCheckout('pay-1');

    expect(await screen.findByText('7.50 USDC')).toBeInTheDocument();
    expect(screen.getByText('7500000 of 10000000 smallest units')).toBeInTheDocument();
    expect(screen.getByText('2.50 USDC')).toBeInTheDocument();
    expect(screen.getByText('ord-101')).toBeInTheDocument();
    expect(screen.getByText('Base Sepolia testnet')).toBeInTheDocument();
    expect(screen.getByText('Merchant absorbs the fee')).toBeInTheDocument();
    expect(screen.getByText('0x2222222222222222222222222222222222222222')).toBeInTheDocument();
    expect(screen.getByText('How this payment splits')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /8\.70/ })).toBeInTheDocument();

    // The stepper's accessible name comes from central text (story N2).
    expect(container.querySelector('[aria-label="Payment progress"]')).not.toBeNull();

    const qrImg = screen.getByAltText('Payment QR code') as HTMLImageElement;
    expect(qrImg.getAttribute('src')).toBe('/api/checkout/pay-1/qr.svg?mode=uri');

    const walletBtn = screen.getByRole('button', { name: 'Pay with browser wallet' });
    const copyBtn = screen.getByRole('button', { name: 'Copy address' });
    expect(walletBtn).toBeEnabled();
    expect(copyBtn).toBeEnabled();

    fireEvent.click(screen.getByRole('button', { name: 'Address only' }));
    expect(qrImg.getAttribute('src')).toBe('/api/checkout/pay-1/qr.svg?mode=address');
    expect(
      screen.getByText(/address-only code does not carry the coin, network or amount/),
    ).toBeInTheDocument();
  });

  it('disables payable actions and hides QR for cancelled, expired, and expiry-unavailable invoices', async () => {
    for (const scenario of [
      {
        payment: makePayment({ status: 'cancelled' }),
        expectedReason: 'This invoice was cancelled. Do not send funds.',
      },
      {
        payment: makePayment({ status: 'expired', expiresAt: new Date(Date.now() - 60_000).toISOString() }),
        expectedReason: 'Invoice expired. Do not send funds.',
      },
      {
        payment: makePayment({ expiresAt: undefined }),
        expectedReason: 'Invoice expiry is unavailable. Do not send funds.',
      },
    ]) {
      vi.clearAllMocks();
      get.mockImplementation((path: string) => {
        if (path.startsWith('/api/checkout/unified/')) {
          return Promise.reject(new ApiError('not found', 404));
        }
        return Promise.resolve({ payment: scenario.payment });
      });

      const { unmount } = renderCheckout('pay-1');
      expect(await screen.findByText(scenario.expectedReason)).toBeInTheDocument();
      expect(screen.queryByAltText('Payment QR code')).not.toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Payment closed' })).toBeDisabled();
      expect(screen.getByRole('button', { name: 'Copy address' })).toBeDisabled();
      expect(screen.getByRole('button', { name: 'Payment code with amount' })).toBeDisabled();
      expect(screen.getByRole('button', { name: 'Address only' })).toBeDisabled();
      unmount();
    }
  });

  it('shows Unavailable instead of guessing when tokenSymbol or tokenDecimals are missing', async () => {
    const payment = makePayment({ tokenSymbol: '', tokenDecimals: undefined });
    get.mockImplementation((path: string) => {
      if (path.startsWith('/api/checkout/unified/')) {
        return Promise.reject(new ApiError('not found', 404));
      }
      return Promise.resolve({ payment });
    });

    renderCheckout('pay-1');
    const unavailable = await screen.findAllByText('Unavailable');
    expect(unavailable.length).toBeGreaterThanOrEqual(3);
  });

  it('supports unified checkout choose step for crypto, fiat UPI, card on-ramp, and Whop including honest refusals', async () => {
    const checkout = makeUnified();
    const payment = makePayment();
    get.mockImplementation((path: string) => {
      if (path === '/api/checkout/unified/uni-1') {
        return Promise.resolve({ checkout });
      }
      if (path === '/api/checkout/pay-1') {
        return Promise.resolve({ payment });
      }
      return Promise.reject(new Error('unexpected path ' + path));
    });

    renderCheckout('uni-1');

    expect(await screen.findByText('Choose how to pay')).toBeInTheDocument();
    const unifiedQr = screen.getByAltText('Payment QR code') as HTMLImageElement;
    expect(unifiedQr.getAttribute('src')).toBe('/api/checkout/unified/uni-1/qr.svg');
    // Deposit address is hidden until crypto rail is chosen.
    expect(screen.queryByText('Deposit address for this invoice only')).not.toBeInTheDocument();

    // Choose fiat UPI
    post.mockResolvedValueOnce({
      rail: 'fiat',
      upiPayload: 'upi://pay?pa=merchant@upi&am=850.00',
      qrSvgUrl: '/api/fiat/checkout/fiat-1/qr.svg',
    });
    fireEvent.click(screen.getByRole('button', { name: 'Pay with UPI (850.00 INR)' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/checkout/unified/uni-1/choose', { rail: 'fiat' }),
    );
    expect(await screen.findByText('upi://pay?pa=merchant@upi&am=850.00')).toBeInTheDocument();

    // Card session honest refusal
    post.mockRejectedValueOnce(new ApiError('card on-ramp is not configured: onramp_provider is not set', 503));
    fireEvent.click(screen.getByRole('button', { name: 'Pay by card (on-ramp)' }));
    expect(
      await screen.findByText(/Pay by card \(on-ramp\) is unavailable: card on-ramp is not configured: onramp_provider is not set/),
    ).toBeInTheDocument();

    // Whop session success
    post.mockResolvedValueOnce({
      session: { id: 'ws-1', unifiedCheckoutId: 'uni-1', fiatInvoiceId: 'fiat-1', status: 'created' },
      purchaseUrl: 'https://whop.com/checkout/ch_test/',
      feeNote: 'Whop settles to your bank account.',
    });
    fireEvent.click(screen.getByRole('button', { name: 'Pay by card (Whop)' }));
    expect(await screen.findByRole('link', { name: 'Continue to Whop card checkout' })).toHaveAttribute(
      'href',
      'https://whop.com/checkout/ch_test/',
    );

    // Choose crypto reveals deposit address and crypto QR
    post.mockResolvedValueOnce({
      rail: 'crypto',
      depositAddress: payment.depositAddress,
      expectedAmount: payment.expectedAmount,
      tokenSymbol: 'USDC',
      chainId: 84532,
      qrSvgUrl: '/api/checkout/pay-1/qr.svg',
    });
    fireEvent.click(screen.getByRole('button', { name: 'Pay with crypto (USDC)' }));
    expect(await screen.findByText('Deposit address for this invoice only')).toBeInTheDocument();
  });
});
