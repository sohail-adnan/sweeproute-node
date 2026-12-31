// Add merchant screen registration (packet REG-SPLIT). The shell loads
// every registration in this folder through routes/index.ts; adding
// a screen is adding a file here, never editing the router.
import { defineRegistration } from './types';

export const registration = defineRegistration('add-merchant', '/add-merchant', 'shell', () => import('../pages/merchant-form-page'), 'MerchantFormPage', undefined, { pageId: 'add-merchant' });
