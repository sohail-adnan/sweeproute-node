// Payout detail screen registration (packet E8). The shell loads
// every registration in this folder through routes/index.ts; adding
// a screen is adding a file here, never editing the router.
import { defineRegistration } from './types';

export const registration = defineRegistration('payout-detail', '/payouts/:id', 'shell', () => import('../pages/payout-detail-page'), 'PayoutDetailPage');
