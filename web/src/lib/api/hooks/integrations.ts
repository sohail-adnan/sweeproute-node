// integrations hooks (story N6). Split out of lib/api/hooks.ts
// (packet REG-SPLIT): one file per screen area; pages import
// hooks from the lib/api/hooks barrel, never from this file
// directly.

import { api } from '../client';
import { useMutation, useQueryClient, type QueryKey } from '@tanstack/react-query';
import { useGetQuery } from './get-query';
import { queryKeys } from './query-keys';
import type {
  BridgePolicy,
  CardOnrampSimpleSession,
  OnrampEmbedSession,
  RemotePatchListResponse,
  ShopifyStatusResponse,
  WhopConnectionResponse,
  WhopConnectionsResponse,
  WhopLedgerResponse,
  WhopPayoutReceiptsResponse,
  WhopSessionsResponse,
} from '../types';

// Integrations hooks (story N6): the routes of the Whop gateway
// (src/api/whop_gateway.rs), Shopify (src/api/shopify.rs), the
// card on-ramp (src/api/card_onramp.rs), the embedded on-ramp
// session reads (src/api/onramp_embed.rs), the smart bridge
// (src/api/smart_bridge.rs) and remote patch
// (src/api/remote_patch.rs). Every route is gated on the node by
// the session plus Casbin (the project routes by the
// merchant-only project gate), so the screen adds no check of
// its own. Reads are the shared bare GET (the get-query
// factory); writes share one mutation factory whose call names
// its route — no page strings a route together by hand. Every
// path is written out in full at its call site or in one of the
// named builders below, exactly as the backend mounts it.

// ── Whop paths the pages name directly ───────────────────────

export function whopConnectPath(projectId: string): string {
  return '/api/projects/' + encodeURIComponent(projectId) + '/whop/connect';
}

export function whopDisconnectPath(projectId: string): string {
  return '/api/projects/' + encodeURIComponent(projectId) + '/whop/disconnect';
}

export function whopRefundPath(projectId: string, sessionId: string): string {
  return (
    '/api/projects/' +
    encodeURIComponent(projectId) +
    '/whop/sessions/' +
    encodeURIComponent(sessionId) +
    '/refund'
  );
}

export function whopOperatorReceiptsPath(connectionId: string): string {
  return '/api/whop/connections/' + encodeURIComponent(connectionId) + '/payout-receipts';
}

// ── Shopify paths ────────────────────────────────────────────

/** The install start: a browser navigation, not a fetch — the
 *  node answers with a redirect to Shopify's authorize page, and
 *  the session cookie is what binds the install to this tenant. */
export function shopifyInstallUrl(shop: string): string {
  return '/api/shopify/install?shop=' + encodeURIComponent(shop);
}

// ── On-ramp embed session paths ──────────────────────────────

export function onrampOperatorSessionPath(sessionId: string): string {
  return '/api/onramp/sessions/' + encodeURIComponent(sessionId);
}

/** The operator-scope key of one embedded on-ramp session:
 *  the shared onramp session key with no project segment. */
export function onrampOperatorSessionKey(sessionId: string) {
  return queryKeys.onrampSession('', sessionId);
}

export function onrampProjectSessionPath(projectId: string, sessionId: string): string {
  return (
    '/api/projects/' +
    encodeURIComponent(projectId) +
    '/onramp/sessions/' +
    encodeURIComponent(sessionId)
  );
}

// ── Card on-ramp session path ────────────────────────────────

export function cardOnrampSessionPath(sessionId: string): string {
  return '/api/card-onramp/sessions/' + encodeURIComponent(sessionId);
}

// ── Remote patch paths ───────────────────────────────────────

export function remotePatchActionPath(patchId: string, action: 'approve' | 'reject' | 'apply' | 'rollback'): string {
  return '/api/remote-patches/' + encodeURIComponent(patchId) + '/' + action;
}

// ── Reads ────────────────────────────────────────────────────

/** One read gated on a single identifier: its query key and
 *  its path are both built from the id, and the read stays
 *  disabled until an id exists. */
function useIdQuery<Res>(key: (id: string) => QueryKey, path: (id: string) => string, id: string | undefined) {
  return useGetQuery<Res>(key(id ?? ''), path(id ?? ''), Boolean(id));
}

export function useShopifyStatus() {
  return useGetQuery<ShopifyStatusResponse>(queryKeys.shopifyStatus, '/api/shopify/status');
}

export function useBridgePolicy() {
  return useGetQuery<BridgePolicy>(queryKeys.bridgePolicy, '/api/smart-bridge/policy');
}

export function useRemotePatches() {
  return useGetQuery<RemotePatchListResponse>(queryKeys.remotePatches, '/api/remote-patches');
}

/** The operator's tenant-wide Whop oversight list (read-only). */
export function useWhopOperatorConnections() {
  return useGetQuery<WhopConnectionsResponse>(queryKeys.whopOperatorConnections, '/api/whop/connections');
}

export function useWhopConnection(projectId: string | undefined) {
  return useIdQuery<WhopConnectionResponse>(
    queryKeys.whopConnection,
    (id) => '/api/projects/' + encodeURIComponent(id) + '/whop/connection',
    projectId,
  );
}

export function useWhopSessions(projectId: string | undefined) {
  return useGetQuery<WhopSessionsResponse>(
    queryKeys.whopSessions(projectId ?? ''),
    `/api/projects/${encodeURIComponent(projectId ?? '')}/whop/sessions`,
    Boolean(projectId),
  );
}

export function useWhopLedger(projectId: string | undefined) {
  return useIdQuery<WhopLedgerResponse>(
    (id) => queryKeys.whopLedger(id),
    (id) => '/api/projects/' + encodeURIComponent(id) + '/whop/ledger',
    projectId,
  );
}

export function useWhopPayoutReceipts(projectId: string | undefined) {
  return useIdQuery<WhopPayoutReceiptsResponse>(
    queryKeys.whopPayoutReceipts,
    (id) => `/api/projects/${encodeURIComponent(id)}/whop/payout-receipts`,
    projectId,
  );
}

export function useWhopOperatorReceipts(connectionId: string | undefined) {
  return useIdQuery<WhopPayoutReceiptsResponse>(
    (id) => queryKeys.whopOperatorReceipts(id),
    whopOperatorReceiptsPath,
    connectionId,
  );
}

/** One sandbox card on-ramp session, read on demand. */
export function useCardOnrampSession(sessionId: string | undefined) {
  return useIdQuery<CardOnrampSimpleSession>(queryKeys.cardOnrampSession, cardOnrampSessionPath, sessionId);
}

/** One embedded on-ramp session in operator scope, on demand. */
export function useOnrampOperatorSession(sessionId: string | undefined) {
  return useIdQuery<OnrampEmbedSession>(onrampOperatorSessionKey, onrampOperatorSessionPath, sessionId);
}

/** One embedded on-ramp session in one project's merchant
 *  scope: gated on both ids, so it keeps its own body instead
 *  of the single-id factory above. */
export function useOnrampProjectSession(projectId: string | undefined, sessionId: string | undefined) {
  return useGetQuery<OnrampEmbedSession>(
    queryKeys.onrampSession(projectId ?? '', sessionId ?? ''),
    onrampProjectSessionPath(projectId ?? '', sessionId ?? ''),
    Boolean(projectId && sessionId),
  );
}

// ── Writes ───────────────────────────────────────────────────

/** One integration write: the call names its route (built by
 *  the path builders above) and carries that route's body shape.
 *  On success every integrations read is invalidated, so lists
 *  and statuses re-read the state the node now holds. */
export function useIntegrationPost<Res, Req = Record<string, unknown>>() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (call: { path: string; body?: Req }) => api.post<Res>(call.path, call.body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ['integrations'] });
    },
  });
}
