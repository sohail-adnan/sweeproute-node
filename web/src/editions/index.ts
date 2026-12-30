// The edition selection (story U0): chosen by build configuration —
// the VITE_EDITION environment variable read at build time — never
// by forking code. `npm run build` / `npm run build:node` build the
// node edition (the default, so the Rust node's embed of web/dist is
// unchanged); `npm run build:cloud` sets VITE_EDITION=cloud and
// emits web/dist-cloud. The shell and the router read only this
// module's `edition` export and stay edition-blind themselves.

import { cloudEdition } from './cloud';
import { nodeEdition } from './node';
import type { EditionConfig } from './types';

export type { EditionConfig, EditionName, RouteEntry, RouteLayout, RouteStatus } from './types';
export { cloudEdition } from './cloud';
export { nodeEdition } from './node';

export const edition: EditionConfig =
  import.meta.env.VITE_EDITION === 'cloud' ? cloudEdition : nodeEdition;
