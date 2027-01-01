// Cloud operators screen registration (story C1).
import { defineRegistration } from './types';

export const registration = defineRegistration(
  'operators',
  '/operators',
  'shell',
  () => import('../pages/cloud-operators-page'),
  'CloudOperatorsPage',
  'cloud',
);
