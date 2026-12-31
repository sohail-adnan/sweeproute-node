// Permissions screen registration (packet REG-SPLIT). The shell loads
// every registration in this folder through routes/index.ts; adding
// a screen is adding a file here, never editing the router.
import { Suspense, lazy } from 'react';
import type { ScreenRegistration } from './types';

const Page = lazy(() =>
  import('../pages/permissions-page').then((m) => ({ default: m.PermissionsPage })),
);

export const registration: ScreenRegistration = {
  id: 'permissions',
  path: '/permissions',
  layout: 'shell',
  element: (
    <Suspense fallback={<div className="p-6 text-muted">Loading permissions...</div>}>
      <Page />
    </Suspense>
  ),
};
