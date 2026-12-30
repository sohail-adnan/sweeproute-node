import { useState, type FormEvent } from 'react';
import { StatusBadge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { ErrorNote } from '../components/ui/error-note';
import { FormField, Input, Select } from '../components/ui/form-field';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { SettingsPage } from '../layouts/settings-page';
import { useProjects, useUpdateWebhook } from '../lib/api/hooks';

// Webhooks (packet F4): the retired pageWebhooks() — the per-project
// webhook state as ledger rows (every project, removed ones
// included), then the change form: a project picker, the address box
// (empty clears the address, as the retired note says), a plain Save
// and a Save-and-rotate-secret action. The retired page sent
// { webhookUrl, rotateSecret } to the same PUT route; a rotated
// secret is shown once, under the form, exactly where the retired
// page showed it, and a save re-read the project list — the hook's
// invalidation does the same.
export function WebhooksPage() {
  const page = pageById('webhooks');
  const t = text.connect.webhooks;
  const projectsQ = useProjects();
  const updateWebhook = useUpdateWebhook();

  const [projectId, setProjectId] = useState('');
  const [webhookUrl, setWebhookUrl] = useState('');
  const [msg, setMsg] = useState('');
  const [secret, setSecret] = useState('');

  if (projectsQ.isLoading) {
    return (
      <SettingsPage title={page.title} sub={page.sub}>
        <p className="text-muted">{text.common.loading}</p>
      </SettingsPage>
    );
  }

  if (projectsQ.isError) {
    return (
      <SettingsPage title={page.title} sub={page.sub}>
        <ErrorNote
          title={text.common.errorTitle}
          body={text.common.errorBody}
          retryLabel={text.common.retry}
          onRetry={() => {
            void projectsQ.refetch();
          }}
        />
      </SettingsPage>
    );
  }

  const projects = projectsQ.data?.projects ?? [];
  // The retired select showed its first option until the operator
  // chose; the controlled select keeps the same effective value.
  const selectedProject = projectId || projects[0]?.id || '';

  const save = (rotateSecret: boolean) => {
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

  return (
    <SettingsPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        <div>
          {projects.map((project) => (
            <LedgerRow
              key={project.id}
              label={project.name}
              sub={
                project.webhookUrl
                  ? fill(t.sendingTo, { url: project.webhookUrl })
                  : t.noWebhook
              }
            >
              <StatusBadge status={project.webhookUrl ? 'live' : 'pending'} />
            </LedgerRow>
          ))}
        </div>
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
            <Button variant="primary" type="submit">
              {t.save}
            </Button>
            <Button variant="ghost" type="button" onClick={() => save(true)}>
              {t.rotate}
            </Button>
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
