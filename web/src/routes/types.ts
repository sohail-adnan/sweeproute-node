// One screen's registration (packet REG-SPLIT). A registration binds
// a screen id to its path, its layout and its lazily loaded element.
// The edition registries (src/editions/) stay the record of which
// routes are active in which edition and carry the nav display
// metadata; a registration's path and layout must agree with the
// registry entry of the same id in every edition that carries it,
// and src/routes/routes.test.ts fails when they drift.
import type { ReactNode } from 'react';
import type { EditionName, RouteLayout } from '../editions';

export interface ScreenRegistration {
  id: string;
  path: string;
  layout: RouteLayout;
  /** Set when the element exists for one edition only (today the
   *  login screen, whose element differs per edition). Absent means
   *  the element serves both editions. */
  edition?: EditionName;
  element: ReactNode;
}
