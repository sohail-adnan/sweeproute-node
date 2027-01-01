import { useState, type FormEvent } from 'react';
import { MutationButton } from '../components/ui/button';
import { FormField, Textarea } from '../components/ui/form-field';
import { FormMessage, useFormMessage } from '../components/ui/form-message';
import { PlannedFormScreen } from '../components/ui/planned-form-screen';
import { fill, text } from '../config/text';
import { usePublishSignedConfig } from '../lib/api/hooks';
import type { SignedConfigPublishRequest, SignedConfigPublishResponse } from '../lib/api/types';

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
  const { msg, failed, reset, succeed, fail } = useFormMessage();

  // The publish answer, shown exactly as the cloud returns it: a
  // confirmation with the operator and epoch on success, the
  // cloud's own refusal line on failure — never a fake success.
  const publishCallbacks = {
    onSuccess: (res: SignedConfigPublishResponse) =>
      succeed(fill(t.publish.published, { operatorId: res.operatorId, epoch: res.epoch })),
    onError: (err: Error) => fail(fill(t.publish.publishFailed, { message: err.message })),
  };

  const onPublish = (event: FormEvent) => {
    event.preventDefault();
    reset();
    let parsed: SignedConfigPublishRequest;
    try {
      parsed = JSON.parse(document) as SignedConfigPublishRequest;
    } catch {
      fail(t.publish.invalidJson);
      return;
    }
    publish.mutate(parsed, publishCallbacks);
  };

  return (
    <PlannedFormScreen
      title={t.title}
      sub={t.sub}
      viewTitle={t.view.title}
      viewLine={t.view.planned}
      panelTitle={t.publish.title}
      panelSub={t.publish.sub}
      onSubmit={onPublish}
    >
      <FormField label={t.publish.documentLabel}>
        <Textarea
          name="signedConfig"
          required
          rows={12}
          placeholder={t.publish.documentPlaceholder}
          value={document}
          onChange={(e) => setDocument(e.target.value)}
        />
      </FormField>
      <MutationButton
        type="submit"
        variant="primary"
      mutation={publish}
      labels={t.publish.publishAction}>
        {t.publish.button}
      </MutationButton>
      <FormMessage msg={msg} failed={failed} />
    </PlannedFormScreen>
  );
}
