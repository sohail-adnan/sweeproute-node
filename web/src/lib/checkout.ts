import { ALLOWLISTED_CHAIN_TOKENS, CHAIN_META } from '../config/chains';
import { api } from './api/client';
import type { Payment, PublicCheckoutResponse } from './api/types';
import { isAddress, type EthereumProvider } from './escrow';

// Public checkout helpers (packet E1): ported from the retired
// web/app.js checkout section so the framework page matches its
// field, expiry, and browser-wallet safety rules.

const PAYABLE_STATUSES = new Set(['pending', 'scanning', 'confirming', 'detected']);
const DIGITS = /^\d+$/;

export function isPaymentPayable(payment: Payment | null | undefined, nowMs = Date.now()): boolean {
  if (!payment) return false;
  const st = String(payment.status || '').toLowerCase();
  if (!PAYABLE_STATUSES.has(st)) return false;
  if (typeof payment.remainingAmount !== 'string' || !DIGITS.test(payment.remainingAmount)) {
    return false;
  }
  if (BigInt(payment.remainingAmount) <= 0n) return false;
  if (!isAddress(payment.tokenAddress) || !isAddress(payment.depositAddress)) return false;
  const chainId = Number(payment.chainId);
  if (!Number.isSafeInteger(chainId) || chainId <= 0) return false;
  const allowed = ALLOWLISTED_CHAIN_TOKENS[chainId];
  if (allowed && String(payment.tokenAddress).toLowerCase() !== allowed) return false;
  if (!payment.expiresAt) return false;
  const expMs = Date.parse(payment.expiresAt);
  return !Number.isNaN(expMs) && expMs > nowMs;
}

export function isPaymentPolling(status: string | undefined): boolean {
  return PAYABLE_STATUSES.has(String(status || '').toLowerCase());
}

export function isPaymentPaid(status: string | undefined): boolean {
  const st = String(status || '').toLowerCase();
  return st === 'complete' || st === 'confirmed' || st === 'swept';
}

export function encodeErc20Transfer(toAddr: string, amountStr: string): string {
  if (!isAddress(toAddr) || typeof amountStr !== 'string' || !DIGITS.test(amountStr)) {
    throw new Error('payment amount or token address is unavailable');
  }
  const cleanTo = String(toAddr).replace(/^0x/i, '').toLowerCase().padStart(64, '0');
  return '0xa9059cbb' + cleanTo + BigInt(amountStr).toString(16).padStart(64, '0');
}

export type CountdownState =
  | { kind: 'unavailable' }
  | { kind: 'expired' }
  | { kind: 'counting'; formatted: string };

export function getCountdownState(expiresAt: string | undefined, nowMs = Date.now()): CountdownState {
  if (!expiresAt) return { kind: 'unavailable' };
  const expMs = Date.parse(expiresAt);
  if (Number.isNaN(expMs)) return { kind: 'unavailable' };
  const rem = Math.floor((expMs - nowMs) / 1000);
  if (rem <= 0) return { kind: 'expired' };
  const mins = String(Math.floor(rem / 60)).padStart(2, '0');
  const secs = String(rem % 60).padStart(2, '0');
  return { kind: 'counting', formatted: mins + ':' + secs };
}

export type WalletPayResult =
  | { outcome: 'no-wallet' }
  | { outcome: 'not-payable' }
  | { outcome: 'changed' }
  | { outcome: 'sent'; txHash: string; explorerUrl: string | null };

export async function sendBrowserWalletPayment(
  payment: Payment,
  ethereumOverride?: EthereumProvider,
): Promise<WalletPayResult> {
  if (!isPaymentPayable(payment)) {
    return { outcome: 'not-payable' };
  }
  const ethereum =
    ethereumOverride ?? (window as unknown as { ethereum?: EthereumProvider }).ethereum;
  if (!ethereum || typeof ethereum.request !== 'function') {
    return { outcome: 'no-wallet' };
  }
  const chainIdNum = Number(payment.chainId);
  const chainHex = '0x' + chainIdNum.toString(16);
  const meta = CHAIN_META[chainIdNum];

  const accounts = (await ethereum.request({ method: 'eth_requestAccounts' })) as string[] | undefined;
  const from = accounts && accounts[0];
  if (!from) throw new Error('No wallet account selected');

  try {
    await ethereum.request({
      method: 'wallet_switchEthereumChain',
      params: [{ chainId: chainHex }],
    });
  } catch (swErr: unknown) {
    const code = (swErr as { code?: number } | null)?.code;
    if (code === 4902 && meta) {
      await ethereum.request({
        method: 'wallet_addEthereumChain',
        params: [
          {
            chainId: chainHex,
            chainName: meta.name,
            rpcUrls: [meta.rpc],
            nativeCurrency: meta.currency,
            blockExplorerUrls: [meta.explorer.replace(/tx\/$/, '')],
          },
        ],
      });
    } else {
      throw swErr;
    }
  }

  // Re-read the invoice from the API right before sending so a stale
  // browser tab cannot pay an expired or already-updated invoice.
  const latestResp = await api.get<PublicCheckoutResponse>(
    '/api/checkout/' + encodeURIComponent(payment.id),
  );
  const latestPayment = latestResp.payment;
  if (!isPaymentPayable(latestPayment)) {
    return { outcome: 'not-payable' };
  }
  if (
    Number(latestPayment.chainId) !== chainIdNum ||
    latestPayment.status !== payment.status ||
    latestPayment.remainingAmount !== payment.remainingAmount ||
    latestPayment.receivedAmount !== payment.receivedAmount ||
    latestPayment.expiresAt !== payment.expiresAt
  ) {
    return { outcome: 'changed' };
  }

  const data = encodeErc20Transfer(
    latestPayment.depositAddress ?? '',
    latestPayment.remainingAmount ?? '',
  );
  const txHash = String(
    await ethereum.request({
      method: 'eth_sendTransaction',
      params: [{ from, to: latestPayment.tokenAddress, data, value: '0x0' }],
    }),
  );
  const explorerUrl =
    meta && /^0x[0-9a-fA-F]{64}$/.test(txHash) ? meta.explorer + txHash : null;
  return { outcome: 'sent', txHash, explorerUrl };
}
