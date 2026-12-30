import { cn } from '../../lib/utils';

// The standard stat card (DESIGN rule 3): the retired .stat — a panel
// with the accent top border, a tabular number and a muted label.
export interface StatCardProps {
  value: string;
  label: string;
  className?: string;
}

export function StatCard({ value, label, className }: StatCardProps) {
  return (
    <div
      className={cn(
        'min-w-0 flex-1 basis-36 rounded-xl border border-line border-t-4 border-t-accent bg-panel p-4 shadow-panel',
        className,
      )}
    >
      <div className="num text-stat font-extrabold">{value}</div>
      <div className="text-sm text-muted">{label}</div>
    </div>
  );
}
