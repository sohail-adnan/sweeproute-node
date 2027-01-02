import { Badge } from '../components/ui/badge';
import { MutationButton } from '../components/ui/button';
import { EmptyState } from '../components/ui/empty-state';
import { LedgerRow } from '../components/ui/ledger-row';
import { ReadState } from '../components/ui/read-state';
import { text } from '../config/text';
import { REGION_SWITCH_REGIONS } from '../lib/api/types';

type CloudRegionsText = typeof text.cloudRegions;

// The region switch table (story C3, split out of the regions page
// in the Gate 6 fix round): the thirteen regions for one operator,
// each with its decided state — on, off, or not decided, three
// honest states — and the actions that set or clear the decision.
// The page owns the query and the mutations; this component renders
// the read's state (prompt, loading, refusal, rows) and reports the
// operator's choices back through onSet / onClear.
export interface CloudRegionsTableProps {
  t: CloudRegionsText;
  status: 'prompt' | 'loading' | 'error' | 'denied' | 'ready';
  errorMessage?: string;
  decided: Map<string, boolean>;
  pendingKey: string;
  successKey: string;
  onSet: (region: string, enabled: boolean) => void;
  onClear: (region: string) => void;
}

export function CloudRegionsTable({ t, status, errorMessage, decided, pendingKey, successKey, onSet, onClear }: CloudRegionsTableProps) {
  if (status === 'prompt') {
    return <EmptyState message={t.prompt} />;
  }
  if (status === 'denied') {
    // C-AUTH Part 2 (cloud issue 246): a 403 is a policy denial, not
    // a load failure and never a session end — its own state, in
    // plain words, while the session stays alive.
    return <EmptyState message={t.notPermitted} />;
  }
  if (status === 'loading' || status === 'error') {
    return <ReadState status={status} loadingText={t.loading} loadFailedText={t.loadFailed} errorMessage={errorMessage} />;
  }
  return (
    <div>
      {REGION_SWITCH_REGIONS.map((region) => {
        const value = decided.get(region);
        return (
          <LedgerRow key={region} label={region}>
            {value === undefined ? (
              <Badge tone="pending">{t.state.undecided}</Badge>
            ) : (
              <Badge tone={value ? 'ok' : 'err'}>{value ? t.state.on : t.state.off}</Badge>
            )}
            {value !== true ? (
              <MutationButton
                mutation={{ isPending: pendingKey === `${region}:on`, isSuccess: successKey === `${region}:on` }}
                labels={t.setAction}
                onClick={() => onSet(region, true)}
              >
                {t.turnOn}
              </MutationButton>
            ) : null}
            {value !== false ? (
              <MutationButton
                mutation={{ isPending: pendingKey === `${region}:off`, isSuccess: successKey === `${region}:off` }}
                labels={t.setAction}
                onClick={() => onSet(region, false)}
              >
                {t.turnOff}
              </MutationButton>
            ) : null}
            {value !== undefined ? (
              <MutationButton
                mutation={{ isPending: pendingKey === `${region}:clear`, isSuccess: successKey === `${region}:clear` }}
                labels={t.clearAction}
                onClick={() => onClear(region)}
              >
                {t.clear}
              </MutationButton>
            ) : null}
          </LedgerRow>
        );
      })}
    </div>
  );
}
