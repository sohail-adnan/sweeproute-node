import { StatusLedgerRows } from '../components/ui';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { QueryPanelPage } from '../layouts/query-panel-page';
import { useBackupStatus } from '../lib/api/hooks';

// Backup (packet F4): the retired pageBackup() — the freshness of
// the newest backup in whole hours (or the no-backup line), whether
// it passed its integrity check, the node's own detail line and the
// backup folder, each with the retired badge: Live only when fresh,
// Live only when verified, Waiting while unverified.
export function BackupPage() {
  const page = pageById('backup');
  const t = text.overviewPages.backup;
  const backupQ = useBackupStatus();
  const b = backupQ.data;
  const freshnessSub =
    b === undefined || b.newestAgeSecs === null || b.newestAgeSecs === undefined
      ? t.noBackup
      : fill(t.ageHours, { hours: Math.round(b.newestAgeSecs / 3600) });

  return (
    <QueryPanelPage page={page} panel={t} query={backupQ}>
      {b ? (
        <StatusLedgerRows
          rows={[
            { label: t.freshness, sub: freshnessSub, status: b.fresh ? 'live' : 'failed' },
            {
              label: t.checked,
              sub: b.verified ? t.verified : t.notVerified,
              status: b.verified ? 'live' : 'pending',
            },
            { label: t.detail, sub: b.detail || t.noDetail },
            { label: t.folder, sub: b.directory || t.folderUnavailable },
          ]}
        />
      ) : null}
    </QueryPanelPage>
  );
}
