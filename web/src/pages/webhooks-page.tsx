import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { MerchantSearchList } from '../components/ui/merchant-search-field';
import { renderPageQueryState } from '../components/ui/page-query-state';
import { Button, FormField, Input, LedgerRow, MutationButton, Panel, Select, StatusBadge } from '../components/ui';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { SettingsPage } from '../layouts/settings-page';
import { useMerchantSearch, useProjects, useUpdateWebhook } from '../lib/api/hooks';

// Webhooks (packet F4): the retired pageWebhooks() — the per-project
// webhook state as ledger rows (every project, removed ones
// included), then the change form: a project picker, the address box
// (empty clears the address, as the retired note says), a plain Save
// and a Save-and-rotate-secret action. The retired page sent
// { webhookUrl, rotateSecret } to the same PUT route; a rotated
// secret is shown once, under the form, exactly where the retired
// page showed it, and a save re-read the project list — the hook's
// invalidation does the same. Packet S2 adds the page-head link to
// Deliveries: after setting a webhook, the operator's next step is
// checking whether the messages arrived.
export function WebhooksPage() {
  const page = pageById('webhooks');
  const t = text.connect.webhooks;
  const [projectId, setProjectId] = useState('');
  const [webhookUrl, setWebhookUrl] = useState('');
  const [msg, setMsg] = useState('');
  const [secret, setSecret] = useState('');

  const projectsQ = useProjects();
  const search = useMerchantSearch(page.permission);
  const updateWebhook = useUpdateWebhook();
  const [saveKind, setSaveKind] = useState<'save' | 'rotate'>('save');

  if (projectsQ.isLoading || projectsQ.isError) {
    return renderPageQueryState(
      page,
      'settings',
      projectsQ.isLoading,
      () => void projectsQ.refetch(),
    );
  }

  const projects = projectsQ.data?.projects ?? [];
  // The retired select showed its first option until the operator
  // chose; the controlled select keeps the same effective value.
  const selectedProject = projectId || projects[0]?.id || '';

  const save = (rotateSecret: boolean) => {
    setSaveKind(rotateSecret ? 'rotate' : 'save');
    if (!selectedProject) {
      setMsg(t.noProjectError);
      setSecret('');
      return;
    }
    updateWebhook.mutate(
      {
        projectId: selectedProject,
        body: { webhookUrl: webhookUrl.trim() || null, rotateSecret },
      },
      {
        onSuccess: (res) => {
          setMsg(fill(t.saved, { name: res.project.name }));
          setSecret(res.webhookSecret ?? '');
        },
        onError: (err) => {
          setMsg(err.message);
          setSecret('');
        },
      },
    );
  };

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    save(false);
  };

  const deliveriesAction = (
    <Button asChild variant="ghost">
      <Link to={pageById('deliveries').path}>{t.seeDeliveries}</Link>
    </Button>
  );

  return (
    <SettingsPage title={page.title} sub={page.sub} actions={deliveriesAction}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        <MerchantSearchList
          items={projects}
          search={search}
          kind="project"
          emptyMessage={t.noProjectOption}
          renderItem={(project) => (
            <LedgerRow
              label={project.name}
              sub={project.webhookUrl ? fill(t.sendingTo, { url: project.webhookUrl }) : t.noWebhook}
            >
              <StatusBadge status={project.webhookUrl ? 'live' : 'pending'} />
            </LedgerRow>
          )}
        />
      </Panel>

      <Panel title={t.changeTitle}>
        <form onSubmit={onSubmit}>
          <FormField label={t.projectLabel}>
            <Select
              name="projectId"
              required
              value={selectedProject}
              onChange={(e) => setProjectId(e.target.value)}
            >
              {projects.length === 0 ? (
                <option value="">{t.noProjectOption}</option>
              ) : (
                projects.map((project) => (
                  <option key={project.id} value={project.id}>
                    {project.name + (project.disabledAt ? t.removedSuffix : '')}
                  </option>
                ))
              )}
            </Select>
          </FormField>
          <FormField label={t.urlLabel}>
            <Input
              name="webhookUrl"
              type="url"
              placeholder={t.urlPlaceholder}
              value={webhookUrl}
              onChange={(e) => setWebhookUrl(e.target.value)}
            />
          </FormField>
          <p className="mb-3 text-sm text-muted">{t.note}</p>
          <div className="flex flex-wrap gap-2">
            <MutationButton
            mutation={{ isPending: updateWebhook.isPending && saveKind === 'save', isSuccess: updateWebhook.isSuccess && saveKind === 'save' }}
            labels={t.actions.save}
              variant="primary"
              type="submit">
              {t.save}
            </MutationButton>
            <MutationButton
              variant="ghost"
              type="button"
              onClick={() => save(true)}
            mutation={{ isPending: updateWebhook.isPending && saveKind === 'rotate', isSuccess: updateWebhook.isSuccess && saveKind === 'rotate' }}
            labels={t.actions.rotate}>
              {t.rotate}
            </MutationButton>
          </div>
          <div role="status" className="mt-2">
            {msg ? <p className="text-sm">{msg}</p> : null}
            {secret ? (
              <div className="mt-2">
                <p>
                  <strong>{t.secretTitle}</strong>
                </p>
                <p className="wrap-anywhere">{secret}</p>
              </div>
            ) : null}
          </div>
        </form>
      </Panel>
    </SettingsPage>
  );
}
