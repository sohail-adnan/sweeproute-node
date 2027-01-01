// Cloud factory deployments screen registration (story C4).
import { defineRegistration } from './types';

export const registration = defineRegistration(
  'deployments',
  '/deployments',
  'shell',
  () => import('../pages/cloud-deployments-page'),
  'CloudDeploymentsPage',
  'cloud',
);
