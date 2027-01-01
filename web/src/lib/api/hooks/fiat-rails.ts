// fiat-rails hooks (story N5). Split out of lib/api/hooks.ts
// (packet REG-SPLIT): one file per screen area; pages import hooks
// from the lib/api/hooks barrel, never from this file directly.

import { useMutation, useQueryClient, type QueryKey } from '@tanstack/react-query';
import { api } from '../client';
import { useGetQuery } from './get-query';
import { queryKeys } from './query-keys';
import type {
  CreateFiatInvoiceRequest,
  CreateFiatRailAccountRequest,
  FiatInvoice,
  FiatInvoicesResponse,
  FiatRailAccount,
  FiatRailAccountsResponse,
  FiatRailBody,
  FiatRailInfo,
  FiatRegionsResponse,
} from '../types';
import type { FiatExchangeInfo, FiatFxInfo, FiatSandboxCollection } from '../types/fiat-rails';

// Fiat-rails hooks (story N5): the rail routes of src/api/fiat/ —
// the region switches read, the seven in-memory rail families
// (SEPA, the EMVCo schemes, KHQR, the Europe pack, SPEI, Egypt,
// Gulf) in operator and merchant scope, and the DB-backed UPI rail
// in operator and project scope. Every route is gated on the node
// by the session plus Casbin (the fiat resource; the project UPI
// routes by the merchant-only project gate), so the screen adds no
// check of its own. Reads are the shared bare GET (the get-query
// factory); writes share one mutation factory whose call names its
// route, built by the one path table below — no page strings a
// route together by hand. The static paths are written out in
// full in the tables, exactly as the backend mounts them; only
// the parameterised tails (a Europe scheme, an invoice id, an
// IBAN) are built.

export type FiatScope = 'operator' | 'merchant';

/** The rail families with an in-memory instruction flow. UPI is
 *  not one of them: it is DB-backed and has its own hooks below. */
export type FiatRailId = 'sepa' | 'emvco' | 'khqr' | 'europe' | 'spei' | 'egypt' | 'gulf';

const INFO_PATHS: Record<FiatRailId, string> = {
  sepa: '/api/fiat/sepa/info',
  emvco: '/api/fiat/emvco/info',
  khqr: '/api/fiat/khqr/info',
  europe: '/api/fiat/europe/info',
  spei: '/api/fiat/spei/info',
  egypt: '/api/fiat/egypt/info',
  gulf: '/api/fiat/gulf/info',
};

const OPERATOR_ACCOUNTS: Record<Exclude<FiatRailId, 'europe'>, string> = {
  sepa: '/api/fiat/sepa/accounts',
  emvco: '/api/fiat/emvco/accounts',
  khqr: '/api/fiat/khqr/accounts',
  spei: '/api/fiat/spei/accounts',
  egypt: '/api/fiat/egypt/accounts',
  gulf: '/api/fiat/gulf/accounts',
};

const OPERATOR_BUILD: Record<Exclude<FiatRailId, 'europe'>, string> = {
  sepa: '/api/fiat/sepa/qr',
  emvco: '/api/fiat/emvco/qr',
  khqr: '/api/fiat/khqr/qr',
  spei: '/api/fiat/spei/instructions',
  egypt: '/api/fiat/egypt/instructions',
  gulf: '/api/fiat/gulf/instructions',
};

// The merchant scope mounts the same handlers under the merchant
// prefix. Its static tables are written as rail/path pairs (the
// operator tables above are records); both shapes feed the one
// record lookup the path builder below uses.
const MERCHANT_ACCOUNTS_PAIRS: [Exclude<FiatRailId, 'europe'>, string][] = [
  ['sepa', '/api/fiat/merchant/sepa/accounts'],
  ['emvco', '/api/fiat/merchant/emvco/accounts'],
  ['khqr', '/api/fiat/merchant/khqr/accounts'],
  ['spei', '/api/fiat/merchant/spei/accounts'],
  ['egypt', '/api/fiat/merchant/egypt/accounts'],
  ['gulf', '/api/fiat/merchant/gulf/accounts'],
];

const MERCHANT_BUILD_PAIRS: [Exclude<FiatRailId, 'europe'>, string][] = [
  ['sepa', '/api/fiat/merchant/sepa/qr'],
  ['emvco', '/api/fiat/merchant/emvco/qr'],
  ['khqr', '/api/fiat/merchant/khqr/qr'],
  ['spei', '/api/fiat/merchant/spei/instructions'],
  ['egypt', '/api/fiat/merchant/egypt/instructions'],
  ['gulf', '/api/fiat/merchant/gulf/instructions'],
];

const MERCHANT_ACCOUNTS = Object.fromEntries(MERCHANT_ACCOUNTS_PAIRS) as Record<
  Exclude<FiatRailId, 'europe'>,
  string
>;
const MERCHANT_BUILD = Object.fromEntries(MERCHANT_BUILD_PAIRS) as Record<
  Exclude<FiatRailId, 'europe'>,
  string
>;

type PaymentPathBuilder = (invoiceId: string) => string;

const OPERATOR_CLAIM: Record<Exclude<FiatRailId, 'europe'>, PaymentPathBuilder> = {
  sepa: (id) => '/api/fiat/sepa/payments/' + encodeURIComponent(id) + '/claim',
  emvco: (id) => '/api/fiat/emvco/payments/' + encodeURIComponent(id) + '/claim',
  khqr: (id) => '/api/fiat/khqr/payments/' + encodeURIComponent(id) + '/claim',
  spei: (id) => '/api/fiat/spei/payments/' + encodeURIComponent(id) + '/claim',
  egypt: (id) => '/api/fiat/egypt/payments/' + encodeURIComponent(id) + '/claim',
  gulf: (id) => '/api/fiat/gulf/payments/' + encodeURIComponent(id) + '/claim',
};

const OPERATOR_CONFIRM: Record<Exclude<FiatRailId, 'europe'>, PaymentPathBuilder> = {
  sepa: (id) => `/api/fiat/sepa/payments/${encodeURIComponent(id)}/confirm`,
  emvco: (id) => `/api/fiat/emvco/payments/${encodeURIComponent(id)}/confirm`,
  khqr: (id) => `/api/fiat/khqr/payments/${encodeURIComponent(id)}/confirm`,
  spei: (id) => `/api/fiat/spei/payments/${encodeURIComponent(id)}/confirm`,
  egypt: (id) => `/api/fiat/egypt/payments/${encodeURIComponent(id)}/confirm`,
  gulf: (id) => `/api/fiat/gulf/payments/${encodeURIComponent(id)}/confirm`,
};

const MERCHANT_CONFIRM: Record<Exclude<FiatRailId, 'europe'>, PaymentPathBuilder> = {
  sepa: (id) => `/api/fiat/merchant/sepa/payments/${encodeURIComponent(id)}/confirm`,
  emvco: (id) => `/api/fiat/merchant/emvco/payments/${encodeURIComponent(id)}/confirm`,
  khqr: (id) => `/api/fiat/merchant/khqr/payments/${encodeURIComponent(id)}/confirm`,
  spei: (id) => `/api/fiat/merchant/spei/payments/${encodeURIComponent(id)}/confirm`,
  egypt: (id) => `/api/fiat/merchant/egypt/payments/${encodeURIComponent(id)}/confirm`,
  gulf: (id) => `/api/fiat/merchant/gulf/payments/${encodeURIComponent(id)}/confirm`,
};

/** The route paths of one rail family in one scope. The Europe
 *  pack nests its four schemes under a {rail} segment; the other
 *  families take their static paths from the tables above.
 *  Merchant scope has no claim route (a claim is the operator
 *  recording a payer reference) and SEPA has no claim or confirm
 *  route at all (its confirmation is the statement match); the
 *  builders exist for every family and the panels only render the
 *  actions their family's route set has. */
export interface FiatRailPaths {
  info: string;
  accounts: string;
  build: string;
  claim: (invoiceId: string) => string;
  confirm: (invoiceId: string) => string;
}

export function fiatRailPaths(rail: FiatRailId, scope: FiatScope, europeRail: string): FiatRailPaths {
  const merchant = scope === 'merchant';
  if (rail === 'europe') {
    const root = (merchant ? '/api/fiat/merchant/europe/' : '/api/fiat/europe/') + encodeURIComponent(europeRail);
    return {
      info: INFO_PATHS.europe,
      accounts: root + '/accounts',
      build: root + '/qr',
      claim: (invoiceId: string) => root + '/payments/' + encodeURIComponent(invoiceId) + '/claim',
      confirm: (invoiceId: string) => root + '/payments/' + encodeURIComponent(invoiceId) + '/confirm',
    };
  }
  return {
    info: INFO_PATHS[rail],
    accounts: (merchant ? MERCHANT_ACCOUNTS : OPERATOR_ACCOUNTS)[rail],
    build: (merchant ? MERCHANT_BUILD : OPERATOR_BUILD)[rail],
    // Merchant scope has no claim route on any family; the claim
    // builder still names the operator path so a panel that asks
    // for it in merchant scope is refused by the node's own gate,
    // never silently rerouted. Panels render claim only in
    // operator scope.
    claim: OPERATOR_CLAIM[rail],
    confirm: merchant ? MERCHANT_CONFIRM[rail] : OPERATOR_CONFIRM[rail],
  };
}

/** Gulf bank-terms path (operator and merchant scope). */
export function gulfBankTermsPath(scope: FiatScope): string {
  return scope === 'merchant' ? '/api/fiat/merchant/gulf/accounts/bank-terms' : '/api/fiat/gulf/accounts/bank-terms';
}

/** SEPA account verify path (operator scope only). */
export function sepaVerifyPath(iban: string): string {
  return '/api/fiat/sepa/accounts/' + encodeURIComponent(iban) + '/verify';
}

/** SEPA statement-match path for one scope. */
export function sepaMatchPath(scope: FiatScope): string {
  return scope === 'merchant' ? '/api/fiat/merchant/sepa/statements/match' : '/api/fiat/sepa/statements/match';
}

/** The region switch states, read from the node's cloud-signed
 *  config surface (GET /api/fiat/regions). Display only: the
 *  switches are edited in the cloud edition (story C3). */
export function useFiatRegions() {
  return useGetQuery<FiatRegionsResponse>(queryKeys.fiatRegions, '/api/fiat/regions');
}

/** One rail family's info answer (fee realities and the
 *  confirmation-source labels), read from its info route. */
export function useFiatRailInfo(rail: FiatRailId) {
  return useGetQuery<FiatRailInfo>(queryKeys.fiatRailInfo(rail), INFO_PATHS[rail]);
}

/** One rail write: the call names its route (built by the path
 *  table above) and carries that route's body shape. The body
 *  type defaults to the per-rail field map; the SEPA statement
 *  match names its own body type (its expectations array is not a
 *  field map). */
export function useFiatRailPost<Res, Req = FiatRailBody>() {
  return useMutation({
    mutationFn: (call: { path: string; body?: Req }) => api.post<Res>(call.path, call.body),
  });
}

// ── Exchange, FX and the sandbox ledger (packet E2) ────────────
//
// The sibling surface of the rails console: the exchange
// conversion status, the FX provider list and rate fetch, and
// the operator-only sandbox ledger (quote, collections,
// simulate-failure). Every route is Casbin-gated on the node
// (the fiat resource, tenant domain), so the screen adds no
// check of its own. Reads are the shared bare GET; writes reuse
// the one rail mutation factory above (useFiatRailPost) with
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

// ── The DB-backed UPI rail ─────────────────────────────────────

function upiAccountsPath(projectId?: string): string {
  return projectId
    ? '/api/projects/' + encodeURIComponent(projectId) + '/fiat/rail-accounts'
    : '/api/fiat/rail-accounts';
}

function upiInvoicesPath(projectId?: string): string {
  return projectId ? '/api/projects/' + encodeURIComponent(projectId) + '/fiat/invoices' : '/api/fiat/invoices';
}

export function useFiatRailAccounts(projectId?: string) {
  return useGetQuery<FiatRailAccountsResponse>(queryKeys.fiatRailAccounts(projectId ?? ''), upiAccountsPath(projectId));
}

export function useFiatInvoices(projectId?: string) {
  return useGetQuery<FiatInvoicesResponse>(queryKeys.fiatInvoices(projectId ?? ''), upiInvoicesPath(projectId));
}

export function useFiatInvoice(projectId: string | undefined, invoiceId: string | undefined) {
  let path = '/api/fiat/invoices/' + encodeURIComponent(invoiceId ?? '');
  if (projectId) {
    path =
      '/api/projects/' + encodeURIComponent(projectId) + '/fiat/invoices/' + encodeURIComponent(invoiceId ?? '');
  }
  return useGetQuery<FiatInvoice>(queryKeys.fiatInvoice(projectId ?? '', invoiceId ?? ''), path, Boolean(invoiceId));
}

export type FiatUpiAction =
  | { kind: 'create-account'; projectId?: string; body: CreateFiatRailAccountRequest }
  | { kind: 'attest-account'; projectId?: string; accountId: string }
  | { kind: 'create-invoice'; projectId?: string; body: CreateFiatInvoiceRequest }
  | { kind: 'confirm-invoice'; projectId?: string; invoiceId: string }
  | { kind: 'cancel-invoice'; projectId?: string; invoiceId: string };

function upiActionPath(action: FiatUpiAction): string {
  switch (action.kind) {
    case 'create-account':
      return upiAccountsPath(action.projectId);
    case 'attest-account':
      return action.projectId
        ? '/api/projects/' +
            encodeURIComponent(action.projectId) +
            '/fiat/rail-accounts/' +
            encodeURIComponent(action.accountId) +
            '/attest'
        : '/api/fiat/rail-accounts/' + encodeURIComponent(action.accountId) + '/attest';
    case 'create-invoice':
      return upiInvoicesPath(action.projectId);
    case 'confirm-invoice':
      return action.projectId
        ? '/api/projects/' +
            encodeURIComponent(action.projectId) +
            '/fiat/invoices/' +
            encodeURIComponent(action.invoiceId) +
            '/confirm'
        : '/api/fiat/invoices/' + encodeURIComponent(action.invoiceId) + '/confirm';
    case 'cancel-invoice':
      return action.projectId
        ? '/api/projects/' +
            encodeURIComponent(action.projectId) +
            '/fiat/invoices/' +
            encodeURIComponent(action.invoiceId) +
            '/cancel'
        : '/api/fiat/invoices/' + encodeURIComponent(action.invoiceId) + '/cancel';
  }
}

export function useFiatUpiAction() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (action: FiatUpiAction) =>
      api.post<FiatInvoice | FiatRailAccount>(upiActionPath(action), 'body' in action ? action.body : undefined),
    onSuccess: (_res, action) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.fiatRailAccounts(action.projectId ?? '') });
      void queryClient.invalidateQueries({ queryKey: queryKeys.fiatInvoices(action.projectId ?? '') });
    },
  });
}
