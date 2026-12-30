import type { ReactNode } from 'react';
import { text } from '../../config/text';
import { edition } from '../../editions';
import { ApiError } from '../../lib/api/client';
import { useCloudStatus, useHealth } from '../../lib/api/hooks';
import type { UserInfo } from '../../lib/api/types';
import { cn } from '../../lib/utils';
import { Button } from '../ui/button';
import { useTheme } from './use-theme';

// The shell topbar: brand (small screens only — the rail carries it on
// desktop, as in the retired shell), the testnet pill, the plain-English
// health and cloud pills, the theme switch and log out. The pill logic
// is a faithful port of refreshHealth() from the retired app.js: never
// a raw code, never a dash.
type PillTone = 'ok' | 'warn' | 'neutral';

function Pill({ tone, children }: { tone: PillTone; children: ReactNode }) {
  return (
    <span
      className={cn(
        'whitespace-nowrap rounded-full px-3 py-2 text-xs font-extrabold',
        tone === 'ok' && 'bg-ok-bg text-ok',
        tone === 'warn' && 'bg-warn-bg text-warn',
        tone === 'neutral' && 'bg-pill text-ink',
      )}
    >
      {children}
    </span>
  );
}

export interface TopBarProps {
  user?: UserInfo;
  onLogout: () => void;
}

export function TopBar({ user, onLogout }: TopBarProps) {
  const { theme, toggle } = useTheme();
  const health = useHealth();
  const cloud = useCloudStatus();
  const s = text.shell;

  let healthLabel: string = s.checkingDatabase;
  let healthTone: PillTone = 'neutral';
  if (health.data) {
    const ok = health.data.postgres === true || health.data.status === 'ok';
    healthLabel = ok ? s.databaseHealthy : s.databaseProblem;
    healthTone = ok ? 'ok' : 'warn';
  } else if (health.error) {
    healthLabel = health.error instanceof ApiError && health.error.status === 401 ? s.databaseNeedsSignIn : s.nodeNotAnswering;
    healthTone = 'warn';
  }

  let cloudLabel: string = s.checkingCloud;
  let cloudTone: PillTone = 'neutral';
  if (!user) {
    cloudLabel = s.cloudAfterSignIn;
  } else if (cloud.data) {
    if (cloud.data.healthy) {
      cloudLabel = s.cloudConnected;
      cloudTone = 'ok';
    } else if (cloud.data.mode === 'standalone') {
      cloudLabel = s.cloudStandalone;
    } else {
      cloudLabel = s.cloudNotConnected;
      cloudTone = 'warn';
    }
  } else if (cloud.error) {
    cloudLabel = cloud.error instanceof ApiError && cloud.error.status === 404 ? s.cloudSwitchedOff : s.cloudNeedsSignIn;
  }

  return (
    <header className="sticky top-0 z-20 border-b border-line bg-panel">
      <div className="mx-auto flex max-w-shell flex-wrap items-center justify-between gap-3 px-4 py-3">
        <div className="flex min-w-0 items-center gap-3 rail:hidden">
          <span
            aria-hidden="true"
            className="flex h-10 w-10 flex-none items-center justify-center rounded-lg bg-accent text-lg font-extrabold text-on-accent"
          >
            {text.brand.mark}
          </span>
          <span className="flex flex-col leading-tight">
            <strong>{text.brand.name}</strong>
            <span className="hidden text-sm text-muted rail:block">{edition.environmentLabel}</span>
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Pill tone="warn">{s.testnetPill}</Pill>
          <Pill tone={healthTone}>{healthLabel}</Pill>
          <Pill tone={cloudTone}>{cloudLabel}</Pill>
          <Button size="sm" variant="ghost" onClick={toggle}>
            {theme === 'dark' ? s.light : s.dark}
          </Button>
          <Button size="sm" variant="danger" onClick={onLogout}>
            {s.logout}
          </Button>
        </div>
      </div>
    </header>
  );
}
