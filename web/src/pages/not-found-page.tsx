import { Link } from 'react-router-dom';
import { Button } from '../components/ui/button';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { text } from '../config/text';

// Defect WA-1: the designed not-found screen for any unmatched path.
// One component serves both editions: it renders inside the shared
// standalone layout (CheckoutPage, the Login/Setup/Forgot-password
// family) and its return action is the router's Link to the edition's
// home route, so the cloud edition's /admin basename is added by
// React Router itself and a signed-out visitor is then routed by
// the edition's session gate to its login screen. All wording comes
// from the central text module.
export function NotFoundPage() {
  const t = text.notFound;
  return (
    <>
      <PageHead title={t.title} />
      <Panel>
        <p className="mb-4 text-muted">{t.body}</p>
        <Button asChild variant="primary">
          <Link to="/">{t.actions.home}</Link>
        </Button>
      </Panel>
    </>
  );
}
