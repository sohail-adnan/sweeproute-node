import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { text } from '../config/text';
import { useCredentialHealth } from '../lib/api/hooks';
import { CloudSecretsTable } from './cloud-secrets-table';

// Secret status (story C6). The cloud's one secret-status surface
// is GET /admin/credential-health on the deployed cloud Worker
// (cloud PR 224; the ingest the node reports to is PR 225) — the
// route the cloud login proves the admin token against — serving
// the latest secret-health report per operator and secret name:
// name, health state, expiry and last report time, and no value of
// any kind. The platform secret store is write-only, and the screen
// says so plainly: there is no reveal, no masked value and no
// rotation action here, because none of those exist. The route
// serves no rotation time, so the screen records that as planned
// wording instead of inventing one.
export function CloudSecretsPage() {
  const t = text.cloudSecrets;
  const healthQ = useCredentialHealth();

  const tableStatus = healthQ.isLoading ? 'loading' : healthQ.isError ? 'error' : 'ready';

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel>
        <p className="text-sm text-muted">{t.writeOnly}</p>
      </Panel>
      <Panel title={t.title}>
        <CloudSecretsTable
          t={t}
          status={tableStatus}
          errorMessage={healthQ.error?.message}
          entries={healthQ.data?.credentialHealth ?? []}
        />
        <p className="mt-3 text-sm text-muted">{t.rotationPlanned}</p>
      </Panel>
    </>
  );
}
