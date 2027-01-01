// Risk and operations screen registration (story N8). The
// shell loads every registration in this folder through
// routes/index.ts; adding a screen is adding a file here,
// never editing the router.
import { defineRegistration } from './types';

export const registration = defineRegistration('risk-operations', '/risk-operations', 'shell', () => import('../pages/risk-operations-page'), 'RiskOperationsPage');
