import type { ReactNode } from 'react';
import { PageHead } from '../components/ui/page-head';

// Layout 5 of 6 (DESIGN rule 2): the settings page — page head, then a
// stack of panels, one per settings group. Panel-style admin surfaces
// (Gmail, Shopify, blacklist settings) use this layout too.
export interface SettingsPageProps {
  title: string;
  sub?: string;
  children: ReactNode;
}

export function SettingsPage({ title, sub, children }: SettingsPageProps) {
  return (
    <>
      <PageHead title={title} sub={sub} />
      <div>{children}</div>
    </>
  );
}
