import { cva, type VariantProps } from 'class-variance-authority';
import type { HTMLAttributes } from 'react';
import { text } from '../../config/text';
import { cn } from '../../lib/utils';

// The standard status badge (DESIGN rule 3): one shape everywhere —
// success / pending / failed / neutral — only the tint changes, exactly
// as the retired .badge family worked. The label arrives as children
// from the central text module via the page (rule 4).
const badgeVariants = cva('whitespace-nowrap rounded-full px-3 py-1 text-xs font-extrabold', {
  variants: {
    tone: {
      ok: 'bg-ok-bg text-ok',
      err: 'bg-err-bg text-danger',
      pending: 'bg-warn-bg text-warn',
      neutral: 'bg-neutral-bg text-muted',
    },
  },
  defaultVariants: { tone: 'neutral' },
});

export type BadgeTone = NonNullable<VariantProps<typeof badgeVariants>['tone']>;

/**
 * Map a payment/record status word to its badge tone. The cases are
 * the retired statusBadge() tone sets (packet F2 completed the port):
 * success for complete/confirmed/swept/delivered/live, failed for
 * failed/expired/cancelled, pending for
 * pending/scanning/confirming/queued/submitted, neutral otherwise.
 * The scaffold's own words (paid/ok/healthy/waiting/error/blocked)
 * keep the tones F0 gave them.
 */
export function statusTone(status: string): BadgeTone {
  switch (status) {
    case 'complete':
    case 'confirmed':
    case 'swept':
    case 'delivered':
    case 'live':
    case 'approved':
    case 'paid':
    case 'ok':
    case 'healthy':
      return 'ok';
    case 'pending':
    case 'scanning':
    case 'confirming':
    case 'queued':
    case 'submitted':
    case 'waiting':
      return 'pending';
    case 'failed':
    case 'expired':
    case 'cancelled':
    case 'error':
    case 'blocked':
      return 'err';
    default:
      return 'neutral';
  }
}

/**
 * The retired statusBadge() as a component (packet F2): a raw status
 * word becomes its plain-English label from the central text module
 * (an unlisted word is shown with its underscores as spaces, an
 * empty status is "Unknown") in the tone statusTone maps it to.
 */
export function StatusBadge({ status }: { status: string }) {
  const s = String(status || '').toLowerCase();
  const label = text.statusLabels[s] ?? (s ? s.replace(/_/g, ' ') : text.statusLabels.unknown);
  return <Badge tone={statusTone(s)}>{label}</Badge>;
}

export interface BadgeProps extends HTMLAttributes<HTMLSpanElement>, VariantProps<typeof badgeVariants> {}

export function Badge({ className, tone, ...props }: BadgeProps) {
  return <span className={cn(badgeVariants({ tone }), className)} {...props} />;
}
