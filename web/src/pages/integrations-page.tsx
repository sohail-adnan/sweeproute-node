import { CardOnrampSection, OnrampEmbedSection } from './integrations-onramp';
import { RemotePatchSection } from './integrations-patch';
import { ShopifySection } from './integrations-shopify';
import { SmartBridgeSection } from './integrations-bridge';
import { WhopSection } from './integrations-whop';
import { Panel } from '../components/ui/panel';
import { pageById, type PageDef } from '../config/nav';
import { text } from '../config/text';
import { ListPage } from '../layouts/list-page';

// Integrations console (story N6): one bound section per
// third-party integration — Whop (with its payout-target
// panel), Shopify, the card on-ramp, the embedded on-ramp
// session reads, the smart bridge and remote patch. The fee
// rule panel states the rule Sohail set on 2026-12-30 for every
// third-party gateway: the USD 1.00 plus 1% platform fee is
// always collected, and the payout destination is the
// merchant's own choice, never a condition. The sections render
// served states only and work out no fee themselves.

export function IntegrationsPage() {
  const page: PageDef = pageById('integrations');
  const t = text.integrations;

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel>
        <p className="text-sm text-muted">{t.feeRule}</p>
      </Panel>

      <WhopSection />
      <ShopifySection />
      <CardOnrampSection />
      <OnrampEmbedSection />
      <SmartBridgeSection />
      <RemotePatchSection />
    </ListPage>
  );
}
