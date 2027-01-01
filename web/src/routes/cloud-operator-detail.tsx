// Cloud operator detail screen registration (story C1).
import { defineRegistration } from './types';

export const registration = defineRegistration(
  'operator-detail',
  '/operators/:id',
  'shell',
  () => import('../pages/cloud-operator-detail-page'),
  'CloudOperatorDetailPage',
  'cloud',
);
