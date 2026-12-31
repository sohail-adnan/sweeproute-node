// One screen's registration (packet REG-SPLIT). A registration binds
// a screen id to its path, its layout and its lazily loaded element.
// The edition registries (src/editions/) stay the record of which
// routes are active in which edition and carry the nav display
// metadata; a registration's path and layout must agree with the
// registry entry of the same id in every edition that carries it,
// and src/routes/routes.test.ts fails when they drift.
import { Suspense, createElement, lazy, type ComponentType, type ReactNode } from 'react';
import { text } from '../config/text';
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

/** Build one screen's registration (Gate 6 fix: the per-screen
 *  registration files all repeated the same lazy() + Suspense shape;
 *  this is the one home for that shape). `load` is the dynamic-import
 *  thunk for the page module and `exportName` the page component's
 *  export inside it. The element is the lazily loaded page inside a
 *  Suspense whose fallback is the shared loading line. `pageProps`
 *  carries the rare extra props a page takes (today only the two
 *  merchant-form screens, which take their pageId). This file is a
 *  .ts file, so the routes glob './*.tsx' never mistakes the helper
 *  for a registration. */
export function defineRegistration<M extends Record<string, unknown>>(
  id: string,
  path: string,
  layout: RouteLayout,
  load: () => Promise<M>,
  exportName: Extract<keyof M, string>,
  edition?: EditionName,
  pageProps?: Record<string, string>,
): ScreenRegistration {
  const Page = lazy(() =>
    load().then((m) => ({
      default: m[exportName] as unknown as ComponentType<Record<string, string>>,
    })),
  );
  return {
    id,
    path,
    layout,
    ...(edition ? { edition } : {}),
    element: createElement(
      Suspense,
      {
        fallback: createElement('p', { className: 'text-muted' }, text.common.loading),
      },
      createElement(Page, pageProps ?? null),
    ),
  };
}
