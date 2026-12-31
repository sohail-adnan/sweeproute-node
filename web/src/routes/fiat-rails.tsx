// Fiat rails screen registration (story N5). The shell loads
// every registration in this folder through routes/index.ts; adding
// a screen is adding a file here, never editing the router.
import { defineRegistration } from './types';

export const registration = defineRegistration('fiat-rails', '/fiat-rails', 'shell', () => import('../pages/fiat-rails-page'), 'FiatRailsPage');
