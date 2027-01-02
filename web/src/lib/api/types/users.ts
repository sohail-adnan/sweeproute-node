// API types for the users area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface UserSummary {
  id?: string;
  email: string;
  role: string;
  totpEnabled: boolean;
}
export interface UsersResponse {
  users: UserSummary[];
}
export interface InviteUserRequest {
  email: string;
  password: string;
  role: string;
}
export interface OperatorPasswordResetResponse {
  ok: boolean;
  userId: string;
  email: string;
  resetPath: string;
  expiresMinutes: number;
  message: string;
}
