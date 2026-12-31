// Cloud licence screen registration (story C3). The shell
// loads every registration in this folder through routes/index.ts;
// adding a screen is adding a file here, never editing the router.
import { defineRegistration } from './types';

export const registration = defineRegistration('licence', '/licence', 'shell', () => import('../pages/cloud-licence-page'), 'CloudLicencePage', 'cloud');
