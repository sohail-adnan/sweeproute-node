import { useNavigate } from 'react-router-dom';
import { StatusBadge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { useTheme } from '../components/shell/use-theme';
import { pageById } from '../config/nav';
import { text } from '../config/text';
import { SettingsPage as SettingsLayout } from '../layouts/settings-page';
import { useOverview } from '../lib/api/hooks';

// Settings (packet F4): the retired pageSettings() — one panel of
// ledger rows from the overview's tenant record (business name,
// mode, operator fee wallet), the fixed platform fee line, the
// testnet environment line with its Waiting badge, and the theme
// row whose button flips the theme. The retired button clicked the
// shell's own theme button; the framework's shell theme switch is
// the shared useTheme hook, and this button calls the same toggle.
// The three shortcut buttons under the panel are the retired page's
// own, to the Cloud link, Backup and Security pages.
export function SettingsPage() {
  const page = pageById('settings');
  const t = text.admin.settings;
  const navigate = useNavigate();
  const { toggle } = useTheme();
  const overviewQ = useOverview();
  const tenant = overviewQ.data?.tenant;

  return (
    <SettingsLayout title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle}>
        <div>
          <LedgerRow label={t.business} sub={tenant?.name || t.nameUnavailable} />
          <LedgerRow label={t.mode} sub={tenant?.mode || t.modeUnavailable} />
          <LedgerRow label={t.feeWallet} sub={tenant?.operatorCollector || t.feeWalletUnset} />
          <LedgerRow label={t.platformFee} sub={t.platformFeeValue} />
          <LedgerRow label={t.environment} sub={t.environmentValue}>
            <StatusBadge status="pending" />
          </LedgerRow>
          <LedgerRow label={t.theme} sub={t.themeValue}>
            <Button variant="ghost" onClick={toggle}>
              {t.themeButton}
            </Button>
          </LedgerRow>
        </div>
        <div className="mt-3 flex flex-wrap gap-2">
          <Button variant="ghost" onClick={() => navigate(pageById('cloud').path)}>
            {t.cloudLink}
          </Button>
          <Button variant="ghost" onClick={() => navigate(pageById('backup').path)}>
            {t.backup}
          </Button>
          <Button variant="ghost" onClick={() => navigate(pageById('security').path)}>
            {t.security}
          </Button>
        </div>
      </Panel>
    </SettingsLayout>
  );
}
