// Setup screen registration (packet REG-SPLIT). The shell loads
// every registration in this folder through routes/index.ts; adding
// a screen is adding a file here, never editing the router.
import { Suspense, lazy } from 'react';
import { text } from '../config/text';
import type { ScreenRegistration } from './types';

const Page = lazy(() =>
  import('../pages/setup-page').then((m) => ({ default: m.SetupPage })),
);

export const registration: ScreenRegistration = {
  id: 'setup',
  path: '/setup',
  layout: 'standalone',
  element: (
    <Suspense fallback={<p className="text-muted">{text.common.loading}</p>}>
      <Page />
    </Suspense>
  ),
};
