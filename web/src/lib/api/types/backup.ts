// API types for the backup area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface BackupStatusResponse {
  directory: string;
  newestFile?: string | null;
  newestAgeSecs: number | null;
  maxAgeSecs?: number;
  fresh: boolean;
  verified: boolean;
  detail: string;
}

/** One announced platform-collector change. The audit log is
 * append-only JSON lines; the entry shape is the cloud's, so the
 * page reads the event name defensively and shows the raw record. */
