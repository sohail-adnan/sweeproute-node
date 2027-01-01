// Cloud scoped keys screen registration (story C2). The shell
// loads every registration in this folder through routes/index.ts;
// adding a screen is adding a file here, never editing the router.
import { defineRegistration } from './types';

export const registration = defineRegistration('keys', '/keys', 'shell', () => import('../pages/cloud-keys-page'), 'CloudKeysPage', 'cloud');
