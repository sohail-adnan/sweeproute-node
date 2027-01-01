// Not-found screen registration (defect WA-1). The catch-all is
// not an edition route — it exists in every edition at path '*',
// so it carries no registry entry; the router appends this element
// as its top-level catch-all route. The registration consistency
// test only checks registrations whose id an edition carries, and
// this id is carried by none, by design.
import { defineRegistration } from './types';

export const registration = defineRegistration('not-found', '*', 'standalone', () => import('../pages/not-found-page'), 'NotFoundPage');
