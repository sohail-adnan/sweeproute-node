import { useState } from 'react';
import { FormField, Input, Select } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { hasNavPermission, pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { FormPage, FormPageBackLink } from '../layouts/form-page';
import { useCreateProject, useProvisionMerchant, useRbacMe } from '../lib/api/hooks';
import type {
  CreateProjectRequest,
  CreateProjectResponse,
  ProvisionMerchantRequest,
  ProvisionMerchantResponse,
} from '../lib/api/types';

// Add merchant (MT-3 -> POST /api/merchants) and Create project (F3 ->
// POST /api/projects): Add merchant provisions a new merchant tenant,
// root owner, and first project; Create project adds a project under
// the caller's tenant. Both gate on the served Casbin permission.
export function MerchantFormPage({ pageId }: { pageId: 'add-merchant' | 'create-project' }) {
  const page = pageById(pageId);
  const meQ = useRbacMe();
  const createProject = useCreateProject();
  const provisionMerchant = useProvisionMerchant();
  const t = text.merchants.form;

  const isMerchantProvision = pageId === 'add-merchant';
  const canCreate = meQ.isSuccess && hasNavPermission(meQ.data?.permissions, page.permission);

  const [name, setName] = useState('');
  const [ownerEmail, setOwnerEmail] = useState('');
  const [projectName, setProjectName] = useState('');
  const [recipientAddress, setRecipientAddress] = useState('');
  const [webhookUrl, setWebhookUrl] = useState('');
  const [feePayerMode, setFeePayerMode] = useState('merchant_absorbs');
  const [markupPct, setMarkupPct] = useState('0');
  const [error, setError] = useState('');
  const [created, setCreated] = useState<CreateProjectResponse | null>(null);
  const [provisioned, setProvisioned] = useState<ProvisionMerchantResponse | null>(null);

  const guardMessage = meQ.isLoading
    ? text.common.loading
    : meQ.isError
      ? t.permissionUnavailable
      : !canCreate
        ? t.noPermission
        : null;
  const backTo = pageById(isMerchantProvision ? 'merchants' : 'projects');
  const backLabel = isMerchantProvision ? t.backToMerchants : t.backToProjects;

  if (guardMessage !== null) {
    return (
      <>
        <FormPageBackLink to={backTo.path} label={backLabel} />
        <Panel title={page.title} sub={page.sub}>
          <p className="text-muted">{guardMessage}</p>
        </Panel>
      </>
    );
  }

  const panelSub = isMerchantProvision ? t.addMerchantSub : t.createProjectSub;

  const onSubmit = () => {
    setError('');
    if (isMerchantProvision) {
      const body: ProvisionMerchantRequest = {
        name,
        ownerEmail,
        projectName,
        recipientAddress,
      };
      provisionMerchant.mutate(body, {
        onSuccess: (res) => {
          setProvisioned(res);
          setName('');
          setOwnerEmail('');
          setProjectName('');
          setRecipientAddress('');
        },
        onError: (err) => {
          setError(err.message);
        },
      });
      return;
    }

    const body: CreateProjectRequest = {
      name,
      recipientAddress,
      feePayerMode,
      operatorFeeBps: Math.round(Number(markupPct || 0) * 100),
    };
    if (webhookUrl) {
      body.webhookUrl = webhookUrl;
    }
    createProject.mutate(body, {
      onSuccess: (res) => {
        setCreated(res);
        setName('');
        setRecipientAddress('');
        setWebhookUrl('');
        setFeePayerMode('merchant_absorbs');
        setMarkupPct('0');
      },
      onError: (err) => {
        setError(err.message);
      },
    });
  };

  return (
    <>
      <FormPageBackLink to={backTo.path} label={backLabel} />
      <FormPage
        title={page.title}
        sub={page.sub}
        submitLabel={page.title}
        error={error}
        onSubmit={onSubmit}
        mutation={isMerchantProvision ? provisionMerchant : createProject}
        labels={isMerchantProvision ? t.addAction : t.createAction}
      >
        <p className="mb-2 text-muted">{panelSub}</p>
        <FormField label={isMerchantProvision ? t.merchantNameLabel : t.nameLabel}>
          <Input
            name="name"
            required
            placeholder={isMerchantProvision ? t.merchantNamePlaceholder : t.namePlaceholder}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
        </FormField>
        {isMerchantProvision ? (
          <>
            <FormField label={t.ownerEmailLabel}>
              <Input
                name="ownerEmail"
                type="email"
                required
                placeholder={t.ownerEmailPlaceholder}
                value={ownerEmail}
                onChange={(e) => setOwnerEmail(e.target.value)}
              />
            </FormField>
            <FormField label={t.projectNameLabel}>
              <Input
                name="projectName"
                required
                placeholder={t.projectNamePlaceholder}
                value={projectName}
                onChange={(e) => setProjectName(e.target.value)}
              />
            </FormField>
          </>
        ) : null}
        <FormField label={t.walletLabel}>
          <Input
            name="recipientAddress"
            required
            placeholder={t.walletPlaceholder}
            value={recipientAddress}
            onChange={(e) => setRecipientAddress(e.target.value)}
          />
        </FormField>
        {!isMerchantProvision ? (
          <>
            <FormField label={t.webhookLabel}>
              <Input
                name="webhookUrl"
                type="url"
                placeholder={t.webhookPlaceholder}
                value={webhookUrl}
                onChange={(e) => setWebhookUrl(e.target.value)}
              />
            </FormField>
            <FormField label={t.feePayerLabel}>
              <Select name="feePayerMode" value={feePayerMode} onChange={(e) => setFeePayerMode(e.target.value)}>
                <option value="merchant_absorbs">{t.feeMerchantAbsorbs}</option>
                <option value="customer_pays">{t.feeCustomerPays}</option>
              </Select>
            </FormField>
            <FormField label={t.markupLabel}>
              <Input
                name="operatorMarkupPct"
                type="number"
                min="0"
                max="15"
                step="0.01"
                value={markupPct}
                onChange={(e) => setMarkupPct(e.target.value)}
              />
            </FormField>
          </>
        ) : null}
      </FormPage>

      {provisioned ? (
        <Panel>
          <p>
            <strong>{t.secretTitle}</strong>
          </p>
          <p className="text-muted">{provisioned.message}</p>
          <p className="wrap-anywhere">{fill(t.apiKeyLine, { key: provisioned.apiKey })}</p>
        </Panel>
      ) : null}

      {created ? (
        <Panel>
          <p>
            <strong>{t.secretTitle}</strong>
          </p>
          <p className="wrap-anywhere">{fill(t.apiKeyLine, { key: created.apiKey })}</p>
          <p className="wrap-anywhere">{fill(t.webhookSecretLine, { secret: created.webhookSecret })}</p>
        </Panel>
      ) : null}
    </>
  );
}
