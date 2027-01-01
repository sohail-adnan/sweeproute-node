import { PageHead } from '../components/ui/page-head';
import type { ListPageProps } from './list-page';

// Layout 5 of 6 (DESIGN rule 2): the settings page — page head, then a
// stack of panels, one per settings group. Panel-style admin surfaces
// (Gmail, Shopify, blacklist settings) use this layout too. Its props
// are the list layout's props, single-homed there: a title, an
// optional sub and page-head actions, then the panel stack.
export type SettingsPageProps = ListPageProps;

export function SettingsPage({ title, sub, actions, children }: SettingsPageProps) {
  return (
    <>
      <PageHead title={title} sub={sub} actions={actions} />
      <div>{children}</div>
    </>
  );
}
