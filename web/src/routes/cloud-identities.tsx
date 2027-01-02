// Cloud admin identities screen registration (C-AUTH Part 4). The
// shell loads every registration in this folder through
// routes/index.ts; adding a screen is adding a file here, never
// editing the router.
import { defineRegistration } from './types';

export const registration = defineRegistration('identities', '/identities', 'shell', () => import('../pages/cloud-identities-page'), 'CloudIdentitiesPage', 'cloud');
