import { useState, type FormEvent } from 'react';
import {
  MutationButton,
  FieldSet,
  FormMessage,
  Panel,
  TextInputField,
  useFormMessage,
} from '../components/ui';
import { fill, text } from '../config/text';
import { ApiError } from '../lib/api/client';
import { useIssueAdminIdentity } from '../lib/api/hooks';

/** The expiry the issue request carries for a lifetime typed in
 *  days: null when the field is empty (no expiry), otherwise the
 *  unix-second instant that many whole days from now. Fractional
 *  days floor to whole days, matching the Worker's whole-second
 *  expiry. */
export function expiresAtFromDays(rawDays: string, nowSeconds: number): number | null {
  const days = Number(rawDays);
  if (rawDays.trim() === '' || !Number.isFinite(days) || days < 1) return null;
  return nowSeconds + Math.floor(days) * 86_400;
}

// The issue form (C-AUTH Part 4): an identity id and an optional
// lifetime in days, grouped in one field set and sent to POST
// /admin/identities exactly as the route reads them. The answer
// carries the identity's token, and this panel follows the
// codebase's shown-once treatment: it appears once, here in the
// panel that issued it, with the plain statement that the cloud
// kept only a hash and can never show it again. It is never persisted, never
// written to the identity list, and starting a new issue clears
// it. A refusal shows the cloud's own line — a 403 is the
// named-admin boundary and renders the screen's not-permitted
// note instead of a generic failure — never a fake success and
// never a token.
export function CloudIdentitiesIssueForm() {
  const t = text.cloudIdentities.issue;
  const page = text.cloudIdentities;
  const issue = useIssueAdminIdentity();
  const { msg, failed, reset, succeed, fail } = useFormMessage();
  const [fields, setFields] = useState({ id: '', expiryDays: '' });
  const [issued, setIssued] = useState<{ id: string; token: string } | null>(null);

  const onIssue = async (event: FormEvent) => {
    event.preventDefault();
    reset();
    setIssued(null);
    try {
      const res = await issue.mutateAsync({
        id: fields.id.trim(),
        expiresAt: expiresAtFromDays(fields.expiryDays, Math.floor(Date.now() / 1000)),
      });
      setIssued({ id: res.id, token: res.token });
      succeed(fill(t.issued, { id: res.id }));
    } catch (err) {
      fail(
        err instanceof ApiError && err.status === 403
          ? page.notPermitted
          : fill(page.actionFailed, { message: (err as Error).message }),
      );
    }
  };

  return (
    <Panel title={t.title} sub={t.sub}>
      {issued !== null ? (
        <div role="status" className="mt-3">
          <p>
            <strong>{fill(page.tokenTitle, { id: issued.id })}</strong>
          </p>
          <p className="wrap-anywhere">{issued.token}</p>
          <p className="text-sm text-muted">{page.tokenNote}</p>
        </div>
      ) : null}
      <form onSubmit={onIssue}>
        <FieldSet legend={t.fieldsLegend}>
          <TextInputField
            label={t.idLabel}
            name="id"
            required
            placeholder={t.idPlaceholder}
            value={fields.id}
            onChange={(e) => setFields({ ...fields, id: e.target.value })}
          />
          <TextInputField
            label={t.expiryLabel}
            name="expiresInDays"
            type="number"
            min="1"
            placeholder={t.expiryPlaceholder}
            value={fields.expiryDays}
            onChange={(e) => setFields({ ...fields, expiryDays: e.target.value })}
          />
        </FieldSet>
        <MutationButton type="submit" variant="primary" mutation={issue} labels={t.issueAction}>
          {t.button}
        </MutationButton>
      </form>
      <FormMessage msg={msg} failed={failed} />
    </Panel>
  );
}
