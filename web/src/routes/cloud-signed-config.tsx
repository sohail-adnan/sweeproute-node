// Cloud signed config screen registration (story C3). The shell
// loads every registration in this folder through routes/index.ts;
// adding a screen is adding a file here, never editing the router.
import { Suspense, lazy } from 'react';
import { text } from '../config/text';
import type { ScreenRegistration } from './types';

const Page = lazy(() =>
  import('../pages/cloud-signed-config-page').then((m) => ({ default: m.CloudSignedConfigPage })),
);

export const registration: ScreenRegistration = {
  id: 'signed-config',
  path: '/signed-config',
  layout: 'shell',
  edition: 'cloud',
  element: (
    <Suspense fallback={<p className="text-muted">{text.common.loading}</p>}>
      <Page />
    </Suspense>
  ),
};
