// Cloud region switches screen registration (story C3). The shell
// loads every registration in this folder through routes/index.ts;
// adding a screen is adding a file here, never editing the router.
import { Suspense, lazy } from 'react';
import { text } from '../config/text';
import type { ScreenRegistration } from './types';

const Page = lazy(() =>
  import('../pages/cloud-regions-page').then((m) => ({ default: m.CloudRegionsPage })),
);

export const registration: ScreenRegistration = {
  id: 'regions',
  path: '/regions',
  layout: 'shell',
  edition: 'cloud',
  element: (
    <Suspense fallback={<p className="text-muted">{text.common.loading}</p>}>
      <Page />
    </Suspense>
  ),
};
