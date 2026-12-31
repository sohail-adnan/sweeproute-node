import { useState, type FormEvent } from 'react';
import { Button } from '../components/ui/button';
import { FormField, Textarea } from '../components/ui/form-field';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { usePublishSignedConfig } from '../lib/api/hooks';
import type { SignedConfigPublishRequest } from '../lib/api/types';

// Signed config (story C3). Publishing goes through the deployed
// cloud Worker's POST /admin/signed-config with the exact WireConfig
// document the platform signing tool produced: the screen parses the
// pasted text only to refuse a non-JSON paste before sending, and
// otherwise sends the document as-is — signature verification, the
// epoch rule and the region-switch publish lock (a mismatch is
// refused with 409) are the Worker's, and its answer is shown
// exactly as it comes back, never as a fake success.
//
// The current-state panel is honest about the read side: the Worker
// exposes no admin read route for the published config (the only
// read, GET /operator/config, answers an operator's scoped key, not
// the admin token), so no state is shown here that this session
// cannot read.
export function CloudSignedConfigPage() {
  const t = text.cloudSignedConfig;
  const publish = usePublishSignedConfig();
  const [document, setDocument] = useState('');
  const [msg, setMsg] = useState('');
  const [failed, setFailed] = useState(false);

  const onPublish = (event: FormEvent) => {
    event.preventDefault();
    setMsg('');
    setFailed(false);
    let parsed: SignedConfigPublishRequest;
    try {
      parsed = JSON.parse(document) as SignedConfigPublishRequest;
    } catch {
      setFailed(true);
      setMsg(t.invalidJson);
      return;
    }
    publish.mutate(parsed, {
      onSuccess: (res) => setMsg(fill(t.published, { operatorId: res.operatorId, epoch: res.epoch })),
      onError: (err) => {
        setFailed(true);
        setMsg(fill(t.publishFailed, { message: err.message }));
      },
    });
  };

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel title={t.viewTitle}>
        <p className="text-muted">{t.viewPlanned}</p>
      </Panel>
      <Panel title={t.publishTitle} sub={t.publishSub}>
        <form onSubmit={onPublish}>
          <FormField label={t.documentLabel}>
            <Textarea
              name="signedConfig"
              required
              rows={12}
              placeholder={t.documentPlaceholder}
              value={document}
              onChange={(e) => setDocument(e.target.value)}
            />
          </FormField>
          <Button type="submit" variant="primary" disabled={publish.isPending}>
            {t.publish}
          </Button>
          {msg ? (
            <p role={failed ? 'alert' : 'status'} className={failed ? 'mt-3 font-bold text-danger' : 'mt-3'}>
              {msg}
            </p>
          ) : null}
        </form>
      </Panel>
    </>
  );
}
