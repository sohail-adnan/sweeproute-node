// API types for the session area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

import type { TenantInfo, UserInfo } from './overview';

// Auth shapes (packet F1): the boot probe and the standalone Setup /
// Login forms. setup-status derives the user from the session cookie
// server-side; the browser stores no signed-in flag (the retired
// shell's boot contract, kept verbatim).
export interface SetupStatusResponse {
  initialized: boolean;
  requiresSetupToken: boolean;
  user: UserInfo | null;
  canRefresh: boolean;
}
export interface LoginRequest {
  email: string;
  password: string;
  totpCode?: string;
}
export interface LoginResponse {
  user: UserInfo;
}
// Forgot password (story U1): request queues the reset email through
// the outbox and always answers the same generic message; complete
// claims the code atomically server-side. The code itself is never
// part of a response and is never stored by the browser.
export interface PasswordResetRequest {
  email: string;
}
export interface PasswordResetCompleteRequest {
  token: string;
  newPassword: string;
}
export interface SetupRequest {
  setupToken: string;
  tenantName: string;
  mode: string;
  operatorCollector?: string;
  email: string;
  password: string;
}
export interface SetupResponse {
  tenant: TenantInfo;
}
export interface ChangePasswordRequest {
  currentPassword: string;
  newPassword: string;
}
export interface MessageResponse {
  message: string;
}
export interface TotpSetupRequest {
  password: string;
  currentCode?: string;
}
export interface TotpSetupResponse {
  base32Secret: string;
  otpauthUri?: string;
  pending?: boolean;
}
export interface TotpVerifyRequest {
  code: string;
}
export interface TotpDisableRequest {
  password: string;
  code: string;
}
