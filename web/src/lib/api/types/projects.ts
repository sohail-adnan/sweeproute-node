// API types for the projects area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface Project {
  id: string;
  name: string;
  recipientAddress: string;
  feePayerMode: string;
  webhookUrl?: string | null;
  operatorFeeBps: number;
  disabledAt?: string | null;
}
export interface ProjectsResponse {
  projects: Project[];
}
// Merchants and Projects shapes (packet F3): project creation (the
// API key and webhook secret are returned once, at creation only),
// the enable/disable action answer, and the sweep-settings save.
// Field names are the API's own camelCase serializations
// (ProjectRecord / SweepSettingRecord in the node's db records, the
// merchant handlers' json! shapes).
export interface CreateProjectRequest {
  name: string;
  recipientAddress: string;
  webhookUrl?: string;
  feePayerMode: string;
  operatorFeeBps: number;
}
export interface CreateProjectResponse {
  project: Project;
  apiKey: string;
  webhookSecret: string;
}
// Operator merchant provisioning (MT-2 / MT-3): POST /api/merchants
// creates the merchant tenant, root owner, first project, and returns
// the one-time API key and provisioning message.
export interface ProvisionMerchantRequest {
  name: string;
  ownerEmail: string;
  projectName: string;
  recipientAddress: string;
}
export interface ProvisionMerchantResponse {
  tenant: { id: string; name: string; mode: string };
  owner: { id: string; email: string; role: string };
  project: Project;
  apiKey: string;
  walletEntry?: unknown | null;
  walletSkippedReason?: string | null;
  message: string;
}
// Project detail (story N3): the single-project read behind
// GET /api/projects/{id} — the same ProjectRecord the list serves,
// plus the creation time the detail screen shows. The handler
// answers { project } in the record's camelCase serialization.
export interface ProjectDetail extends Project {
  createdAt: string;
}
export interface ProjectDetailResponse {
  project: ProjectDetail;
}
export interface ProjectActionResponse {
  project: Project;
  openDeposits: number;
  paidDeposits: number;
  message: string;
}
