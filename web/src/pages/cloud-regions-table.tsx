import { Badge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { EmptyState } from '../components/ui/empty-state';
import { LedgerRow } from '../components/ui/ledger-row';
import { fill, text } from '../config/text';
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
  status: 'prompt' | 'loading' | 'error' | 'ready';
  errorMessage?: string;
  decided: Map<string, boolean>;
  busy: boolean;
  onSet: (region: string, enabled: boolean) => void;
  onClear: (region: string) => void;
}

export function CloudRegionsTable({ t, status, errorMessage, decided, busy, onSet, onClear }: CloudRegionsTableProps) {
  if (status === 'prompt') {
    return <EmptyState message={t.prompt} />;
  }
  if (status === 'loading') {
    return <p className="text-muted">{t.loading}</p>;
  }
  if (status === 'error') {
    return (
      <p role="alert" className="font-bold text-danger">
        {fill(t.loadFailed, { message: errorMessage ?? '' })}
      </p>
    );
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
              <Button disabled={busy} onClick={() => onSet(region, true)}>
                {t.turnOn}
              </Button>
            ) : null}
            {value !== false ? (
              <Button disabled={busy} onClick={() => onSet(region, false)}>
                {t.turnOff}
              </Button>
            ) : null}
            {value !== undefined ? (
              <Button disabled={busy} onClick={() => onClear(region)}>
                {t.clear}
              </Button>
            ) : null}
          </LedgerRow>
        );
      })}
    </div>
  );
}
