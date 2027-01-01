import { useState } from 'react';
import { FormField, Input } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { shopifyInstallUrl, useIntegrationPost, useShopifyStatus } from '../lib/api/hooks';
import type { ShopifyLinkRequest, ShopifyShopResponse } from '../lib/api/types';
import { useActiveProjects } from './form-shared';
import {
  IntegrationForm,
  ProjectPicker,
  QuerySectionState,
  RowShell,
  ServedResult,
  collectBody,
  fieldSpec,
  useFieldValues,
} from './integrations-shared';

// The Shopify section of the Integrations console (story N6):
// the registered shops with their bridge outcome counts and
// recent outcomes, the browser install start, the shop-to-
// project link form and the token-pair refresh. Token values
// exist only inside the node's secret manager; the status
// surface serves references' state only, and that is all this
// screen ever renders.

export function ShopifySection() {
  const t = text.integrations.shopify;
  const statusQ = useShopifyStatus();
  const { projects } = useActiveProjects();
  const [installShop, setInstallShop] = useState('');
  const [linkProject, setLinkProject] = useState('');
  const linkFields = useFieldValues();
  const refreshFields = useFieldValues();
  const link = useIntegrationPost<ShopifyShopResponse, ShopifyLinkRequest>();
  const refresh = useIntegrationPost<ShopifyShopResponse, { shop: string }>();

  const shops = statusQ.data?.shops ?? [];
  const linkSpecs = [fieldSpec('shop', t.shopField), fieldSpec('chainId', t.chainField, { kind: 'number' })];
  const refreshSpecs = [fieldSpec('shop', t.shopField)];

  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <QuerySectionState query={statusQ} isEmpty={shops.length === 0} emptyMessage={t.shopsEmpty} />
      {statusQ.data ? (
        <p className="text-sm">
          {fill(t.configured, { state: statusQ.data.configured ? t.yes : t.no })}
        </p>
      ) : null}
      {shops.map((shop) => (
        <RowShell
          key={shop.shop}
          label={fill(t.shopLine, { shop: shop.shop, status: shop.status })}
          right={fill(t.invoicesCreated, { count: String(shop.invoicesCreated) })}
        >
          <p className="text-sm text-muted">{fill(t.connected, { state: shop.connected ? t.yes : t.no })}</p>
          {shop.scopes ? <p className="text-sm text-muted">{fill(t.scopes, { scopes: shop.scopes })}</p> : null}
          {shop.linkedProjectId ? (
            <p className="text-sm text-muted">{fill(t.linkedProject, { projectId: shop.linkedProjectId })}</p>
          ) : (
            <p className="text-sm text-muted">{t.notLinked}</p>
          )}
          {shop.chainId !== null ? (
            <p className="text-sm text-muted">{fill(t.chain, { chainId: String(shop.chainId) })}</p>
          ) : null}
          {shop.recentOrders.length > 0 ? (
            <>
              <p className="text-sm font-bold">{t.recentOrdersTitle}</p>
              {shop.recentOrders.map((order) => (
                <p key={order.shopifyOrderId} className="text-sm text-muted">
                  {fill(t.orderLine, { orderId: order.shopifyOrderId, status: order.status })}
                  {order.detail ? ' · ' + order.detail : ''}
                </p>
              ))}
            </>
          ) : null}
        </RowShell>
      ))}

      <h3>{t.install.title}</h3>
      <p className="text-sm text-muted">{t.install.note}</p>
      <FormField label={t.shopField.label}>
        <Input
          aria-label={t.shopField.label}
          placeholder={t.shopField.placeholder}
          value={installShop}
          onChange={(e) => setInstallShop(e.target.value)}
        />
      </FormField>
      {installShop.trim() ? (
        <p>
          <a href={shopifyInstallUrl(installShop.trim())}>{t.install.submit}</a>
        </p>
      ) : null}

      <h3>{t.link.title}</h3>
      <p className="text-sm text-muted">{t.link.note}</p>
      <ProjectPicker projects={projects} value={linkProject} onChange={setLinkProject} />
      <IntegrationForm
        specs={linkSpecs}
        fields={linkFields}
        submitLabel={t.link.submit}
        onSubmit={(event) => {
          event.preventDefault();
          const body = collectBody(linkSpecs, linkFields.values);
          link.mutate({
            path: '/api/shopify/link',
            body: { shop: String(body.shop ?? ''), projectId: linkProject, chainId: Number(body.chainId ?? 0) },
          });
        }}
      >
        <ServedResult isError={link.isError} errorMessage={link.error?.message} data={link.data} />
      </IntegrationForm>

      <h3>{t.refreshTitle}</h3>
      <IntegrationForm
        note={t.refreshNote}
        specs={refreshSpecs}
        fields={refreshFields}
        submitLabel={t.refreshSubmit}
        onSubmit={(event) => {
          event.preventDefault();
          refresh.mutate({ path: '/api/shopify/token-refresh', body: { shop: refreshFields.values.shop ?? '' } });
        }}
      >
        <ServedResult isError={refresh.isError} errorMessage={refresh.error?.message} data={refresh.data} />
      </IntegrationForm>
    </Panel>
  );
}
