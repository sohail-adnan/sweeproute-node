// fiat-lab hooks (packet E2). Split out of the N5 fiat-rails hooks
// file (hook-file cleanup): one file per screen area; pages import
// hooks from the lib/api/hooks barrel, never from this file
// directly. The exchange, FX and sandbox sections are the sibling
// surface of the rails console, not rail families, so their hooks
// live in their own home and the N5 file holds only the rails.

import type { QueryKey } from '@tanstack/react-query';
import { useGetQuery } from './get-query';
import { queryKeys } from './query-keys';
import type { FiatExchangeInfo, FiatFxInfo, FiatSandboxCollection } from '../types/fiat-rails';

// ── Exchange, FX and the sandbox ledger (packet E2) ────────────
//
// The sibling surface of the rails console: the exchange
// conversion status, the FX provider list and rate fetch, and
// the operator-only sandbox ledger (quote, collections,
// simulate-failure). Every route is Casbin-gated on the node
// (the fiat resource, tenant domain), so the screen adds no
// check of its own. Reads are the shared bare GET; writes reuse
// the one rail mutation factory in fiat-rails.ts (useFiatRailPost) with
// their own body and answer types. The static paths are written
// out in full, exactly as the backend mounts them; only the
// collection id tail is built.

export const EXCHANGE_INFO_PATH = '/api/fiat/exchange/info';
export const EXCHANGE_CONVERT_PATH = '/api/fiat/exchange/convert';
export const FX_INFO_PATH = '/api/fiat/fx/info';
export const FX_FETCH_PATH = '/api/fiat/fx/fetch';
export const SANDBOX_QUOTE_PATH = '/api/fiat/sandbox/quote';
export const SANDBOX_COLLECTIONS_PATH = '/api/fiat/sandbox/collections';

/** One sandbox collection read path, built from its id. */
export function sandboxCollectionPath(id: string): string {
  return '/api/fiat/sandbox/collections/' + encodeURIComponent(id);
}

/** One sandbox collection's simulate-failure path. */
export function sandboxSimulateFailurePath(id: string): string {
  return sandboxCollectionPath(id) + '/simulate-failure';
}

/** The two lab info reads share this one factory: each names
 *  only its key, its path and its answer type. */
function useLabInfo<Res>(queryKey: QueryKey, path: string) {
  return useGetQuery<Res>(queryKey, path);
}

/** The exchange conversion status (GET /api/fiat/exchange/info):
 *  sandbox and test-fixture environments only, no client
 *  configured, and the parked reason verbatim. */
export const useFiatExchangeInfo = () => useLabInfo<FiatExchangeInfo>(queryKeys.fiatExchangeInfo, EXCHANGE_INFO_PATH);

/** The FX provider list (GET /api/fiat/fx/info), with each
 *  provider's served attribution line. */
export const useFiatFxInfo = () => useLabInfo<FiatFxInfo>(queryKeys.fiatFxInfo, FX_INFO_PATH);

/** One sandbox collection read back by id (GET
 *  /api/fiat/sandbox/collections/{id}); an unknown id is the
 *  node's 404, rendered as the read failure. Enabled only once
 *  the operator has an id to look up. */
export function useFiatSandboxCollection(id: string) {
  return useGetQuery<FiatSandboxCollection>(
    queryKeys.fiatSandboxCollection(id),
    sandboxCollectionPath(id),
    id.trim() !== '',
  );
}
