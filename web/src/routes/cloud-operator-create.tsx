// Cloud operator create screen registration (story C1).
import { defineRegistration } from './types';

export const registration = defineRegistration(
  'operator-create',
  '/operators/new',
  'shell',
  () => import('../pages/cloud-operator-create-page'),
  'CloudOperatorCreatePage',
  'cloud',
);
