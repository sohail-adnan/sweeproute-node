// channels hooks (story N7). Split out of lib/api/hooks.ts
// (packet REG-SPLIT): one file per screen area; pages import
// hooks from the lib/api/hooks barrel, never from this file
// directly.

import { useGetQuery } from './get-query';
import { useRoutedPost, useRoutedPut } from './post-mutation';
import { queryKeys } from './query-keys';
import type {
  EmailOutboxResponse,
  GmailAllowlistRequest,
  GmailConnectionResponse,
  GmailConnectionsResponse,
} from '../types';

// Channels hooks (story N7): the routes of the per-merchant
// Gmail bank-alert channel (src/api/fiat/gmail_rails.rs: OAuth
// connect, connection status and disconnect in the operator
// scope and in each merchant's project scope, the operator's
// read-only connections list, and the allowlist writes) and of
// the email outbox viewer (src/api/email_outbox.rs: the read
// route this story adds — before it, the outbox table had
// producers and a drain job but no HTTP read). Every route is
// gated on the node by the session plus Casbin (the Gmail
// routes by the fiat gate, in the tenant domain or the project
// domain; the outbox read by the settings read in the tenant
// domain), so the screen adds no check of its own. Reads are
// the shared bare GET (the get-query factory); writes share
// the routed mutation factories whose call names its route —
// no page strings a route together by hand. Every path is
// written out in full at its call site or in one of the named
// builders below, exactly as the backend mounts it.

// ── Gmail paths ──────────────────────────────────────────────

export const gmailOperatorConnectionPath = '/api/fiat/gmail/connection';
export const gmailOperatorConnectPath = '/api/fiat/gmail/connect';
export const gmailOperatorDisconnectPath = '/api/fiat/gmail/disconnect';
export const gmailOperatorAllowlistPath = '/api/fiat/gmail/allowlist';
export const gmailConnectionsPath = '/api/fiat/gmail/connections';

export function gmailProjectConnectionPath(projectId: string): string {
  return `/api/projects/${encodeURIComponent(projectId)}/fiat/gmail/connection`;
}

export function gmailProjectConnectPath(projectId: string): string {
  return `/api/projects/${encodeURIComponent(projectId)}/fiat/gmail/connect`;
}

export function gmailProjectDisconnectPath(projectId: string): string {
  return `/api/projects/${encodeURIComponent(projectId)}/fiat/gmail/disconnect`;
}

export function gmailProjectAllowlistPath(projectId: string): string {
  return `/api/projects/${encodeURIComponent(projectId)}/fiat/gmail/allowlist`;
}

// ── Email outbox path ────────────────────────────────────────

export const emailOutboxPath = '/api/email/outbox';

// ── Reads ────────────────────────────────────────────────────

export function useGmailOperatorConnection() {
  return useGetQuery<GmailConnectionResponse>(queryKeys.gmailOperatorConnection, gmailOperatorConnectionPath);
}

export function useGmailConnections() {
  return useGetQuery<GmailConnectionsResponse>(queryKeys.gmailConnections, gmailConnectionsPath);
}

export function useGmailProjectConnection(projectId: string) {
  return useGetQuery<GmailConnectionResponse>(
    queryKeys.gmailProjectConnection(projectId),
    gmailProjectConnectionPath(projectId),
    Boolean(projectId),
  );
}

export function useEmailOutbox() {
  return useGetQuery<EmailOutboxResponse>(queryKeys.emailOutbox, emailOutboxPath);
}

// ── Writes ───────────────────────────────────────────────────

/** One channels POST: the call names its route (built by the
 *  path builders above) and carries that route's body shape. */
export function useChannelsPost<Res, Req = Record<string, unknown>>() {
  return useRoutedPost<Res, Req>(['channels']);
}

/** One channels PUT (the allowlist writes): the call names
 *  its route and carries the full replacement allowlist. */
export function useChannelsPut() {
  return useRoutedPut<GmailConnectionResponse, GmailAllowlistRequest>(['channels']);
}
