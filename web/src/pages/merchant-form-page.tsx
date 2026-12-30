import { useState } from 'react';
import { FormField, Input, Select } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { FormPage } from '../layouts/form-page';
import { useCreateProject } from '../lib/api/hooks';
import type { CreateProjectRequest, CreateProjectResponse } from '../lib/api/types';

// Add merchant and Create project (packet F3): the retired
// merchantForm() both pages shared, field for field — name, wallet
// address, optional webhook address, who pays the fee, and the
// operator markup in percent (sent as basis points). The webhook
// address is left out of the request when the box is empty, exactly
// as the retired form dropped it. Success shows the API key and
// webhook secret once, in their own block, and clears the form back
// to its defaults, as the retired form.reset() did; a failure shows
// the server's message. The two pages differ only in the panel
// wording the retired pages passed to the shared form.
export function MerchantFormPage({ pageId }: { pageId: 'add-merchant' | 'create-project' }) {
  const page = pageById(pageId);
  const createProject = useCreateProject();
  const t = text.merchants.form;

  const [name, setName] = useState('');
  const [recipientAddress, setRecipientAddress] = useState('');
  const [webhookUrl, setWebhookUrl] = useState('');
  const [feePayerMode, setFeePayerMode] = useState('merchant_absorbs');
  const [markupPct, setMarkupPct] = useState('0');
  const [error, setError] = useState('');
  const [created, setCreated] = useState<CreateProjectResponse | null>(null);

  const panelSub = pageId === 'add-merchant' ? t.addMerchantSub : t.createProjectSub;

  const onSubmit = () => {
    setError('');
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
      <FormPage title={page.title} sub={page.sub} submitLabel={page.title} error={error} onSubmit={onSubmit}>
        <p className="mb-2 text-muted">{panelSub}</p>
        <FormField label={t.nameLabel}>
          <Input
            name="name"
            required
            placeholder={t.namePlaceholder}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
        </FormField>
        <FormField label={t.walletLabel}>
          <Input
            name="recipientAddress"
            required
            placeholder={t.walletPlaceholder}
            value={recipientAddress}
            onChange={(e) => setRecipientAddress(e.target.value)}
          />
        </FormField>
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
      </FormPage>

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
