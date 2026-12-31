// Create project screen registration (packet REG-SPLIT). The shell loads
// every registration in this folder through routes/index.ts; adding
// a screen is adding a file here, never editing the router.
import { Suspense, lazy } from 'react';
import { text } from '../config/text';
import type { ScreenRegistration } from './types';

const Page = lazy(() =>
  import('../pages/merchant-form-page').then((m) => ({ default: m.MerchantFormPage })),
);

export const registration: ScreenRegistration = {
  id: 'create-project',
  path: '/create-project',
  layout: 'shell',
  element: (
    <Suspense fallback={<p className="text-muted">{text.common.loading}</p>}>
      <Page pageId="create-project" />
    </Suspense>
  ),
};
