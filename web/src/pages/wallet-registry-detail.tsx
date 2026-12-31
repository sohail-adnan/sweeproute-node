import type { UseQueryResult } from '@tanstack/react-query';
import { Panel } from '../components/ui/panel';
import { ReadState } from '../components/ui/read-state';
import { fill, text } from '../config/text';
import { useMerchantWallet, useOperatorWallet } from '../lib/api/hooks';
import type { WalletRegistryEntry } from '../lib/api/types';
import { WalletHead, minor } from './wallet-registry-shared';

// The one-wallet detail (story N4): the single-wallet read of the
// operator route or of one project's merchant route, rendered in
// one panel — the two thin wrappers at the bottom differ only in
// which read they run. The fields are the served record's own:
// scope, status and verification, the fee auto-sweep threshold and
// hard cap a signed policy set (or their absence), the applied
// policy epoch and the allowance reporting flag.
function WalletDetailPanel({ walletQ }: { walletQ: UseQueryResult<WalletRegistryEntry> }) {
  const t = text.walletRegistry;
  const entry = walletQ.data;
  const status = walletQ.isLoading ? 'loading' : walletQ.isError || !entry ? 'error' : 'ready';
  const feeSweepText = !entry
    ? ''
    : entry.feeSweepThresholdMinor === null || entry.feeSweepThresholdMinor === undefined
      ? t.detail.feeSweep.none
      : fill(t.detail.feeSweep.line, {
          threshold: minor(entry.feeSweepThresholdMinor),
          hardCap: minor(entry.feeSweepHardCapMinor),
        });
  return (
    <Panel title={t.detail.panelTitle} sub={t.detail.panelSub}>
      <ReadState
        status={status}
        loadingText={text.common.loading}
        loadFailedText={t.detail.loadFailed}
        errorMessage={walletQ.error?.message}
      />
      {entry ? (
        <div>
          <WalletHead entry={entry} />
          <p className="text-sm text-muted">
            {entry.scope.scope === 'merchant'
              ? fill(t.detail.scopeMerchant, { merchantId: entry.scope.merchantId })
              : t.detail.scopeOperator}
          </p>
          <p className="text-sm text-muted">{feeSweepText}</p>
          <p className="text-sm text-muted">{fill(t.detail.policyEpochLine, { epoch: String(entry.policyEpoch) })}</p>
          <p className="text-sm text-muted">
            {fill(t.detail.reporting.line, {
              state: entry.allowanceReportingEnabled ? t.detail.reporting.on : t.detail.reporting.off,
            })}
          </p>
        </div>
      ) : null}
    </Panel>
  );
}

export function OperatorWalletDetail({ walletId }: { walletId: string }) {
  return <WalletDetailPanel walletQ={useOperatorWallet(walletId)} />;
}

export function MerchantWalletDetail({ projectId, walletId }: { projectId: string; walletId: string }) {
  return <WalletDetailPanel walletQ={useMerchantWallet(projectId, walletId)} />;
}
