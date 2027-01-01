import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { useBridgePolicy, useIntegrationPost } from '../lib/api/hooks';
import type { BridgeQuoteRequest, BridgeValidation } from '../lib/api/types';
import {
  QuerySectionState,
  SpecPostForm,
  useFieldValues,
} from './integrations-shared';
import { specsFrom } from './form-shared';

// The smart-bridge section of the Integrations console
// (story N6): the operator policy the node validates against,
// and the quote validation form. Validation is the only action
// the node offers: a validated quote is not an execution and
// marks nothing paid, and the answer carries the spread
// recomputed from the amounts — the provider-reported spread
// the form sends is an input to the check, never the result.

export function SmartBridgeSection() {
  const t = text.integrations.bridge;
  const policyQ = useBridgePolicy();
  const fields = useFieldValues();

  const specs = specsFrom([
    ['amountIn', t.amountIn],
    ['amountOutMin', t.amountOutMin],
    ['providerFee', t.providerFee],
    ['reportedSpreadBps', t.reportedSpread, { kind: 'number' }],
    ['expiryTs', t.expiry, { kind: 'number' }],
    ['provider', t.providerField],
  ]);
  const validate = useIntegrationPost<BridgeValidation, BridgeQuoteRequest>();

  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <h3>{t.policyTitle}</h3>
      <QuerySectionState query={policyQ} isEmpty={false} emptyMessage="" />
      {policyQ.data ? (
        <p className="text-sm">
          {fill(t.policyLine, {
            spread: String(policyQ.data.maxSpreadBps),
            window: String(policyQ.data.maxQuoteWindowSecs),
          })}
        </p>
      ) : null}

      <h3>{t.validateTitle}</h3>
      <SpecPostForm
        specs={specs}
        fields={fields}
        submitLabel={t.validateSubmit}
        mutation={validate}
        path="/api/smart-bridge/quotes/validate"
      >
        {validate.data ? (
          <>
            <p className="text-sm">
              {fill(t.resultSpread, { spread: String(validate.data.effectiveSpreadBps) })}
            </p>
            <p className="text-sm text-muted">
              {fill(t.resultValidatedAt, { at: String(validate.data.validatedAtTs) })}
            </p>
            <p className="text-sm text-muted">
              {fill(t.resultTestOnly, { state: String(validate.data.testOnly) })}
            </p>
          </>
        ) : null}
      </SpecPostForm>
    </Panel>
  );
}
