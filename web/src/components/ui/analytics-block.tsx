import { useState } from 'react';
import { text } from '../../config/text';
import { useAnalyticsTotals } from '../../lib/api/hooks';
import type { AnalyticsRange } from '../../lib/api/types';
import { formatTokenUnits } from '../../lib/utils';
import { Panel } from './panel';
import { SkeletonHandoff } from './skeleton';
import { StatCard } from './stat-card';

// The N-UI1 analytics block: ranged totals (7 / 30 / 90 days and
// all time) computed by the node's Polars analytics engine from
// its own payment records, served by GET /api/analytics/totals.
// One shared block for the Overview (tenant-wide) and the merchant
// project view (projectId set): the range is a view control held
// in this component's state only — it is never stored, and
// changing it only re-reads with a different range.
//
// Micro-interactions on this surface (checklist names and
// numbers): 1 skeleton handoff (SkeletonHandoff, 200ms crossfade
// in the shape of the stat cards), 2 tab pill glide (the range
// pill slides over the 300ms --motion-tab-glide token), 7 number
// roll (money totals render through the rolling StatCard digits).
// Items 3, 4, 5, 6, 8, 9 and 10 do not apply here: there is no
// like control, no photo, no card tilt target, no size/step
// snap, no sheet, and no pay or destructive confirm on this read
// surface (recorded in the N-UI1 packet report).

const RANGES: AnalyticsRange[] = ['7d', '30d', '90d', 'all'];

export function AnalyticsBlock({ projectId }: { projectId?: string }) {
  const [range, setRange] = useState<AnalyticsRange>('30d');
  const totalsQ = useAnalyticsTotals(range, projectId);
  const t = text.overview.analytics;
  const groups = totalsQ.data?.groups ?? [];
  const activeIndex = RANGES.indexOf(range);

  const money = (raw: string, decimals: number, symbol: string) => {
    const formatted = formatTokenUnits(raw, decimals);
    return formatted === text.common.unavailable ? formatted : `${formatted} ${symbol}`;
  };

  return (
    <Panel title={t.title} sub={t.sub}>
      <div
        role="tablist"
        aria-label={t.rangeLabel}
        className="relative mb-4 flex w-full max-w-md rounded-full border border-line bg-panel p-1"
      >
        <span
          aria-hidden="true"
          className="tab-pill absolute inset-y-1 rounded-full bg-accent"
          style={{ width: `calc((100% - 0.5rem) / ${RANGES.length})`, transform: `translateX(${activeIndex * 100}%)`, left: '0.25rem' }}
        />
        {RANGES.map((r) => (
          <button
            key={r}
            role="tab"
            aria-selected={range === r}
            onClick={() => setRange(r)}
            className={
              'relative z-10 flex-1 rounded-full px-3 py-1.5 text-sm font-bold ' +
              (range === r ? 'text-white' : 'text-muted')
            }
          >
            {t.ranges[r]}
          </button>
        ))}
      </div>

      <SkeletonHandoff loading={totalsQ.isLoading} loadingLabel={t.loading} rows={1}>
        {groups.length === 0 ? (
          <p className="text-muted">{t.empty}</p>
        ) : (
          groups.map((g) => (
            <div key={`${g.projectId ?? 'all'}-${g.tokenSymbol}-${g.tokenDecimals}`} className="mb-4 flex flex-wrap gap-3">
              <StatCard rolling value={money(g.volume, g.tokenDecimals, g.tokenSymbol)} label={t.volume} />
              <StatCard value={String(g.count)} label={t.payments} />
              <StatCard value={String(g.paidCount)} label={t.paid} />
              <StatCard value={String(g.expiredCount)} label={t.expired} />
              <StatCard
                rolling
                value={money(g.operatorCommission, g.tokenDecimals, g.tokenSymbol)}
                label={t.operatorCommission}
              />
              <StatCard
                rolling
                value={money(g.platformCommission, g.tokenDecimals, g.tokenSymbol)}
                label={t.platformCommission}
              />
            </div>
          ))
        )}
      </SkeletonHandoff>
    </Panel>
  );
}
