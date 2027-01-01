import { pageById } from '../config/nav';
import { text } from '../config/text';
import * as layout from '../layouts/list-page';
import { EmailOutboxSection } from './channels-outbox';
import { GmailMerchantSection, GmailOperatorSection } from './channels-gmail';
import { MutedLine } from './form-shared';

// Channels (story N7): the per-merchant Gmail panel and the
// email outbox viewer. Each merchant connects his own Gmail
// mailbox inside his own project scope; the operator connects
// his own in the tenant scope and reads every connection in
// his tenant as health-only oversight. The outbox viewer binds
// the read route this story builds first — before it, no
// route served the outbox at all. Both panels render served
// states only: no token value, no secret reference, and no
// outbox parameters (a password reset row's parameters carry
// the raw reset token, and the viewer never serves them).

export function ChannelsPage() {
  const page = pageById('channels');

  return (
    <layout.ListPage title={page.title} sub={page.sub}>
      <MutedLine>{text.channels.head.intro}</MutedLine>

      <GmailOperatorSection />
      <GmailMerchantSection />
      <EmailOutboxSection />
    </layout.ListPage>
  );
}
