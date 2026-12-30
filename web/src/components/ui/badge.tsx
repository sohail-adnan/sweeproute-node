import { cva, type VariantProps } from 'class-variance-authority';
import type { HTMLAttributes } from 'react';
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

/** Map a payment/record status word to its badge tone. */
export function statusTone(status: string): BadgeTone {
  switch (status) {
    case 'complete':
    case 'paid':
    case 'ok':
    case 'healthy':
      return 'ok';
    case 'pending':
    case 'confirming':
    case 'waiting':
      return 'pending';
    case 'failed':
    case 'error':
    case 'blocked':
      return 'err';
    default:
      return 'neutral';
  }
}

export interface BadgeProps extends HTMLAttributes<HTMLSpanElement>, VariantProps<typeof badgeVariants> {}

export function Badge({ className, tone, ...props }: BadgeProps) {
  return <span className={cn(badgeVariants({ tone }), className)} {...props} />;
}
