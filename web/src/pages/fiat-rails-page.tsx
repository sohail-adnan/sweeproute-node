import { SelectField } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { pageById, projectPermissions } from '../config/nav';
import { text } from '../config/text';
import { RegisteredListPage } from '../layouts/list-page';
import { useFiatRegions, useRbacMe, type FiatRailId, type FiatScope } from '../lib/api/hooks';
import { useState } from 'react';
import { ExchangeSection, FxSection, SandboxSection } from './fiat-rails-lab';
import { RailPanel } from './fiat-rails-rail';
import { RegionSwitchList } from './fiat-rails-shared';
import { UpiSection } from './fiat-rails-upi';
import { UnifiedCheckoutSection } from './risk-operations-sections';

// Fiat rails console (story N5): the rail routes of src/api/fiat/
// as one rails section — the region switch states read from the
// node's cloud-signed config surface, the UPI rail's accounts and
// invoices, and one panel per in-memory rail family (SEPA, the
// EMVCo schemes, KHQR, the Europe pack, SPEI, Egypt, Gulf), each
// in operator or merchant scope. The fee rule panel states the
// settled rule and the Family B state exactly as the backend has
// it today; the screens render served states only and change no
// confirm behaviour. The switches are display only here — they
// are edited in the cloud edition (story C3), and this console
// offers no edit control and no local override for them.
// Packet E2 adds the sibling sections beside the rails: the
// exchange conversion status (parked, rendered verbatim), the
// FX providers and rate fetch, and the operator sandbox ledger
// (quote, collections, simulate-failure) — a test-only surface
// that never presents itself as live money movement.

const RAILS: FiatRailId[] = ['sepa', 'emvco', 'khqr', 'europe', 'spei', 'egypt', 'gulf'];

export function FiatRailsPage() {
  const page = pageById('fiat-rails');
  const t = text.fiatRails;
  const [scope, setScope] = useState<FiatScope>('operator');
  const regionsQ = useFiatRegions();
  const meQ = useRbacMe();
  const { canRead: canReadProjects, canCreate: canCreateProject } = projectPermissions(
    meQ.isSuccess,
    meQ.data?.permissions,
  );

  return (
    <RegisteredListPage page={page}>
      <Panel>
        <p className="text-sm text-muted">{t.feeRule}</p>
        <p className="text-sm text-muted">{t.familyB}</p>
      </Panel>

      <Panel title={t.regions.panelTitle} sub={t.regions.panelSub}>
        <RegionSwitchList query={regionsQ} />
      </Panel>

      <Panel>
        <SelectField
          label={t.scope.label}
          aria-label={t.scope.label}
          value={scope}
          onChange={(e) => setScope(e.target.value as FiatScope)}
          options={[
            { value: 'operator', label: t.scope.operator },
            { value: 'merchant', label: t.scope.merchant },
          ]}
        />
        <p className="text-sm text-muted">{t.scope.note}</p>
      </Panel>

      <ExchangeSection />
      <FxSection />
      <SandboxSection />
      <UpiSection />
      {RAILS.map((rail) => (
        <RailPanel key={rail + ':' + scope} rail={rail} scope={scope} />
      ))}
      <UnifiedCheckoutSection
        canReadProjects={canReadProjects}
        canCreateProject={canCreateProject}
        permissionPending={meQ.isLoading}
        permissionError={meQ.isError}
      />
    </RegisteredListPage>
  );
}
