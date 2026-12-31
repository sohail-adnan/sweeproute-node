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
export interface ProjectActionResponse {
  project: Project;
  openDeposits: number;
  paidDeposits: number;
  message: string;
}
