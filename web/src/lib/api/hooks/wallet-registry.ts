// wallet-registry hooks (story N4). Split out of lib/api/hooks.ts
// (packet REG-SPLIT): one file per screen area; pages import hooks
// from the lib/api/hooks barrel, never from this file directly.

import { useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { useGetQuery } from './get-query';
import { queryKeys } from './query-keys';
import type {
  RegisterWalletRegistryRequest,
  VerifyWalletRegistryRequest,
  WalletRegistryAllowanceRequest,
  WalletRegistryAuditResponse,
  WalletRegistryEntry,
  WalletRegistryFeePullsResponse,
  WalletRegistryStatusRequest,
  WalletRegistryWalletsResponse,
} from '../types';

// Wallet-registry hooks (story N4): the twelve registry routes of
// src/api/wallet_registry.rs — the operator wallets (list, register,
// one, verify, status, allowance), the merchant wallets of one
// project (list, register, one, status), the fee pulls and the
// registry audit. Every route is tenant- or project-gated on the
// node's session + Casbin path (the fiat resource); the screen adds
// no check of its own. The reads are the shared bare GET (the
// get-query factory); the writes share one mutation whose action
// names its route and the keys it invalidates, so the screen
// re-reads what the node holds after every change.
export function useOperatorWallets(enabled = true) {
  return useGetQuery<WalletRegistryWalletsResponse>(queryKeys.walletRegistryWallets, '/api/wallet-registry/wallets', enabled);
}
export function useOperatorWallet(walletId: string | undefined) {
  return useGetQuery<WalletRegistryEntry>(
    queryKeys.walletRegistryWallet(walletId ?? ''),
    '/api/wallet-registry/wallets/' + encodeURIComponent(walletId ?? ''),
    Boolean(walletId),
  );
}
export function useMerchantWallets(projectId: string | undefined) {
  return useGetQuery<WalletRegistryWalletsResponse>(
    queryKeys.walletRegistryMerchantWallets(projectId ?? ''),
    '/api/projects/' + encodeURIComponent(projectId ?? '') + '/wallet-registry/wallets',
    Boolean(projectId),
  );
}
export function useMerchantWallet(projectId: string | undefined, walletId: string | undefined) {
  return useGetQuery<WalletRegistryEntry>(
    queryKeys.walletRegistryMerchantWallet(projectId ?? '', walletId ?? ''),
    '/api/projects/' +
      encodeURIComponent(projectId ?? '') +
      '/wallet-registry/wallets/' +
      encodeURIComponent(walletId ?? ''),
    Boolean(projectId && walletId),
  );
}
export function useFeePulls() {
  return useGetQuery<WalletRegistryFeePullsResponse>(queryKeys.walletRegistryFeePulls, '/api/wallet-registry/fee-pulls');
}
export function useRegistryAudit() {
  return useGetQuery<WalletRegistryAuditResponse>(queryKeys.walletRegistryAudit, '/api/wallet-registry/audit');
}

/** One wallet-registry write: the action names which of the six
 *  write routes it calls and carries that route's body shape. */
export type WalletRegistryAction =
  | { kind: 'register-operator'; body: RegisterWalletRegistryRequest }
  | { kind: 'register-merchant'; projectId: string; body: RegisterWalletRegistryRequest }
  | { kind: 'verify-operator'; walletId: string; body: VerifyWalletRegistryRequest }
  | { kind: 'operator-status'; walletId: string; body: WalletRegistryStatusRequest }
  | { kind: 'merchant-status'; projectId: string; walletId: string; body: WalletRegistryStatusRequest }
  | { kind: 'operator-allowance'; walletId: string; body: WalletRegistryAllowanceRequest };

function actionPath(action: WalletRegistryAction): string {
  switch (action.kind) {
    case 'register-operator':
      return '/api/wallet-registry/wallets';
    case 'register-merchant':
      return '/api/projects/' + encodeURIComponent(action.projectId) + '/wallet-registry/wallets';
    case 'verify-operator':
      return '/api/wallet-registry/wallets/' + encodeURIComponent(action.walletId) + '/verify';
    case 'operator-status':
      return '/api/wallet-registry/wallets/' + encodeURIComponent(action.walletId) + '/status';
    case 'merchant-status':
      return (
        '/api/projects/' +
        encodeURIComponent(action.projectId) +
        '/wallet-registry/wallets/' +
        encodeURIComponent(action.walletId) +
        '/status'
      );
    case 'operator-allowance':
      return '/api/wallet-registry/wallets/' + encodeURIComponent(action.walletId) + '/allowance';
  }
}

function actionKeys(action: WalletRegistryAction): readonly (readonly string[])[] {
  switch (action.kind) {
    case 'register-operator':
      return [queryKeys.walletRegistryWallets];
    case 'register-merchant':
      return [queryKeys.walletRegistryMerchantWallets(action.projectId)];
    case 'verify-operator':
    case 'operator-status':
    case 'operator-allowance':
      return [queryKeys.walletRegistryWallets, queryKeys.walletRegistryWallet(action.walletId)];
    case 'merchant-status':
      return [
        queryKeys.walletRegistryMerchantWallets(action.projectId),
        queryKeys.walletRegistryMerchantWallet(action.projectId, action.walletId),
      ];
  }
}

export function useWalletRegistryAction() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (action: WalletRegistryAction) =>
      api.post<WalletRegistryEntry>(actionPath(action), action.body),
    onSuccess: (_res, action) => {
      for (const key of actionKeys(action)) {
        void queryClient.invalidateQueries({ queryKey: key });
      }
      void queryClient.invalidateQueries({ queryKey: queryKeys.walletRegistryAudit });
    },
  });
}
