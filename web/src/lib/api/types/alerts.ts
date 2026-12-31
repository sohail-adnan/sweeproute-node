// API types for the alerts area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

// Overview remainders, Connect and Admin shapes (packet F4): alerts,
// backup status, the platform-collector audit and veto, the API-key
// rotation answer, the webhook save, webhook deliveries, the user
// list and invite, and the account security calls (change password,
// two-factor setup / verify / disable). Field names are the API's own
// camelCase serializations (Alert / BackupStatus / WebhookDeliveryRecord
// / UserSummary in the node's records, the handlers' json! shapes).
export interface AlertRow {
  kind: string;
  severity: string;
  message: string;
}
export interface AlertsResponse {
  alerts: AlertRow[];
}
