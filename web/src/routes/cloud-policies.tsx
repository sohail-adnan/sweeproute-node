// Cloud fee policies screen registration (story C4).
import { defineRegistration } from './types';

export const registration = defineRegistration(
  'policies',
  '/policies',
  'shell',
  () => import('../pages/cloud-policies-page'),
  'CloudPoliciesPage',
  'cloud',
);
