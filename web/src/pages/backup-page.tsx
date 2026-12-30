import { StatusBadge } from '../components/ui/badge';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { ApiError } from '../lib/api/client';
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

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {backupQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : backupQ.isError ? (
          <p role="alert" className="font-bold text-danger">
            {backupQ.error instanceof ApiError && backupQ.error.status === 404
              ? text.money.loadError.switchedOff
              : fill(text.money.loadError.failed, { message: backupQ.error.message })}
          </p>
        ) : b ? (
          <div>
            <LedgerRow
              label={t.freshness}
              sub={
                b.newestAgeSecs === null || b.newestAgeSecs === undefined
                  ? t.noBackup
                  : fill(t.ageHours, { hours: Math.round(b.newestAgeSecs / 3600) })
              }
            >
              <StatusBadge status={b.fresh ? 'live' : 'failed'} />
            </LedgerRow>
            <LedgerRow label={t.checked} sub={b.verified ? t.verified : t.notVerified}>
              <StatusBadge status={b.verified ? 'live' : 'pending'} />
            </LedgerRow>
            <LedgerRow label={t.detail} sub={b.detail || t.noDetail} />
            <LedgerRow label={t.folder} sub={b.directory || t.folderUnavailable} />
          </div>
        ) : null}
      </Panel>
    </ListPage>
  );
}
