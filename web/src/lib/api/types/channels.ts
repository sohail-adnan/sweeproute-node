// API types for the channels area (story N7). Split out of
// lib/api/types.ts (packet REG-SPLIT): pages and hooks import
// every type from the lib/api/types barrel, never from this file
// directly. Every shape below mirrors the JSON its handler in
// src/api/ serves — field for field, nullability included — so
// a screen can render a served value exactly as the node sent
// it and never has to invent one.

// ── Gmail bank-alert channel (src/api/fiat/gmail_rails.rs) ───

/** One trusted bank sender on a connection's allowlist: the
 *  sender address and the DKIM domain the trust gate checks. */
export interface GmailAllowlistEntry {
  sender: string;
  dkimDomain: string;
}

/** The public connection shape the Gmail handlers serve. It
 *  carries no token value, no secret reference and no
 *  fingerprint — health and configuration fields only. */
export interface GmailConnection {
  id: string;
  projectId: string | null;
  accountScope: string;
  emailAddress: string;
  status: string;
  connected: boolean;
  allowlist: GmailAllowlistEntry[];
  tokenExpiresAt: number | null;
  lastPolledAt: string | null;
  lastError: string | null;
  createdAt: string;
}

export interface GmailConnectionResponse {
  connection: GmailConnection;
}

export interface GmailConnectionsResponse {
  connections: GmailConnection[];
}

/** The connect answer: Google's consent URL for this scope.
 *  The browser navigates to it; the callback binds the grant
 *  to the tenant and scope by its single-use state nonce. */
export interface GmailConnectResponse {
  authorizeUrl: string;
}

export interface GmailAllowlistRequest {
  allowlist: GmailAllowlistEntry[];
}

// ── Email outbox viewer (src/api/email_outbox.rs) ────────────

/** One outbox row as the viewer serves it: delivery state
 *  only. There is deliberately no params field — a password
 *  reset row's params carry the raw reset token, and the
 *  viewer never serves it. */
export interface EmailOutboxEntry {
  id: string;
  template: string;
  recipient: string;
  status: string;
  attempts: number;
  lastError: string | null;
  createdAt: string;
  sentAt: string | null;
}

export interface EmailOutboxResponse {
  emails: EmailOutboxEntry[];
}
