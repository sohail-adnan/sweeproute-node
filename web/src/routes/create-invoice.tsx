// Create invoice screen registration (packet REG-SPLIT). The shell loads
// every registration in this folder through routes/index.ts; adding
// a screen is adding a file here, never editing the router.
import { Suspense, lazy } from 'react';
import { text } from '../config/text';
import type { ScreenRegistration } from './types';

const Page = lazy(() =>
  import('../pages/create-invoice-page').then((m) => ({ default: m.CreateInvoicePage })),
);

export const registration: ScreenRegistration = {
  id: 'create-invoice',
  path: '/create-invoice',
  layout: 'shell',
  element: (
    <Suspense fallback={<p className="text-muted">{text.common.loading}</p>}>
      <Page />
    </Suspense>
  ),
};
