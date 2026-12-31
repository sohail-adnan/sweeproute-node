// API types for the webhooks area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

import type { Project } from './projects';

export interface UpdateWebhookRequest {
  webhookUrl: string | null;
  rotateSecret: boolean;
}
export interface UpdateWebhookResponse {
  project: Project;
  webhookSecret?: string;
}
export interface WebhookDelivery {
  id: string;
  projectId: string;
  eventType: string;
  attempts: number;
  status: string;
  lastHttpStatus?: number | null;
  lastError?: string | null;
}
export interface DeliveriesResponse {
  deliveries: WebhookDelivery[];
}
