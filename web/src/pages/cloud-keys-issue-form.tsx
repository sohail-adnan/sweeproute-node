import { useState, type FormEvent } from 'react';
import { MutationButton, FieldSet, FormMessage, OperatorIdField, Panel, TextInputField, useFormMessage } from '../components/ui';
import { fill, text } from '../config/text';
import { useIssueOperatorKey } from '../lib/api/hooks';
import { OPERATOR_KEY_SCOPES, type OperatorKeyScope } from '../lib/api/types';

// The issue form (story C2, split out of the scoped keys page in
// the Gate 6 fix round): key id, operator and the scope pick from
// the Worker's own Scope vocabulary, sent to POST
// /admin/operators/keys exactly as the route reads them. The
// answer carries the key material, and this panel follows the
// codebase's shown-once treatment (the API keys screen's rotation
// notice): the material appears once, here in the panel that
// issued it, with the plain statement that the cloud kept only a
// hash and can never show it again. It is never persisted, never
// written to the key list, and starting a new issue clears it. A
// refusal shows the cloud's own line — never a fake success and
// never material.
export function CloudKeysIssueForm() {
  const t = text.cloudKeys.issue;
  const issue = useIssueOperatorKey();
  const { msg, failed, reset, succeed, fail } = useFormMessage();
  const [keyId, setKeyId] = useState('');
  const [operatorId, setOperatorId] = useState('');
  const [scopes, setScopes] = useState<OperatorKeyScope[]>(['config-read']);
  const [issuedSecret, setIssuedSecret] = useState<string | null>(null);

  const toggleScope = (scope: OperatorKeyScope) =>
    setScopes((prev) => (prev.includes(scope) ? prev.filter((s) => s !== scope) : [...prev, scope]));

  const onIssue = (event: FormEvent) => {
    event.preventDefault();
    reset();
    setIssuedSecret(null);
    issue.mutate(
      { keyId: keyId.trim(), operatorId: operatorId.trim(), scopes },
      {
        onSuccess: (res) => {
          setIssuedSecret(res.secretHex);
          succeed(fill(t.issued, { keyId: res.keyId, operatorId: res.operatorId }));
        },
        onError: (err) => fail(fill(text.cloudKeys.actionFailed, { message: err.message })),
      },
    );
  };

  return (
    <Panel title={t.title} sub={t.sub}>
      <form onSubmit={onIssue}>
        <TextInputField
          label={t.keyIdLabel}
          name="keyId"
          required
          placeholder={t.keyIdPlaceholder}
          value={keyId}
          onChange={(e) => setKeyId(e.target.value)}
        />
        <OperatorIdField label={t.operatorLabel} placeholder={t.operatorPlaceholder} value={operatorId} onChange={setOperatorId} />
        <FieldSet legend={t.scopesLegend}>
          {OPERATOR_KEY_SCOPES.map((scope) => (
            <label key={scope} className="flex items-center gap-2 py-1">
              <input type="checkbox" checked={scopes.includes(scope)} onChange={() => toggleScope(scope)} />
              <span>
                {scope} — {t.scope[scope]}
              </span>
            </label>
          ))}
        </FieldSet>
        <MutationButton
          type="submit"
          variant="primary"
        mutation={issue}
        labels={t.issueAction}>
          {t.button}
        </MutationButton>
        <FormMessage msg={msg} failed={failed} />
      </form>
      {issuedSecret !== null ? (
        <div role="status" className="mt-3">
          <p>
            <strong>{t.secretTitle}</strong>
          </p>
          <p className="wrap-anywhere">{issuedSecret}</p>
          <p className="text-sm text-muted">{t.secretNote}</p>
        </div>
      ) : null}
    </Panel>
  );
}
