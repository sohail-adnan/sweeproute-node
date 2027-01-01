// Cloud audit log screen registration (story C5). The shell loads
// every registration in this folder through routes/index.ts;
// adding a screen is adding a file here, never editing the router.
import { defineRegistration } from './types';

export const registration = defineRegistration('audit', '/audit', 'shell', () => import('../pages/cloud-audit-page'), 'CloudAuditPage', 'cloud');
