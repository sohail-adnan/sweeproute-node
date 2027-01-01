// The edition selection (story U0): chosen by build configuration —
// the VITE_EDITION environment variable read at build time — never
// by forking code. `npm run build` / `npm run build:node` build the
// node edition (the default, so the Rust node's embed of web/dist is
// unchanged); `npm run build:cloud` sets VITE_EDITION=cloud and
// emits web/dist-cloud. The shell and the router read only this
// module's `edition` export and stay edition-blind themselves.

import { matchRoutes } from 'react-router-dom';
import { cloudEditionConfig } from './cloud';
import { nodeEditionConfig } from './node';
import type { EditionConfig, EditionConfigBase, RouteEntry, SectionDef } from './types';

export type {
  EditionConfig,
  EditionName,
  RouteEntry,
  RouteLayout,
  RouteStatus,
  SectionDef,
} from './types';

export function deriveSections(config: EditionConfigBase): SectionDef[] {
  return config.navGroups.map((group) => {
    const childPages = config.routes
      .filter(
        (route) =>
          route.parentId !== undefined && group.pages.some((page) => page.id === route.parentId),
      )
      .map((route) => config.pageById(route.id));
    return {
      id: group.id,
      label: group.label,
      homeId: group.homeId,
      pages: [...group.pages, ...childPages],
    };
  });
}

export function routeForPath(
  config: Pick<EditionConfig, 'routes'>,
  pathname: string,
): RouteEntry | undefined {
  const shellRoutes = config.routes.filter(
    (route) => route.layout === 'shell' && route.status === 'active',
  );
  const matches = matchRoutes(
    shellRoutes.map((route) => ({ id: route.id, path: route.path })),
    pathname,
  );
  const id = matches?.[matches.length - 1]?.route.id;
  return id ? shellRoutes.find((route) => route.id === id) : undefined;
}

export const nodeEdition: EditionConfig = {
  ...nodeEditionConfig,
  sections: deriveSections(nodeEditionConfig),
};
export const cloudEdition: EditionConfig = {
  ...cloudEditionConfig,
  sections: deriveSections(cloudEditionConfig),
};

export const edition: EditionConfig = import.meta.env.VITE_EDITION === 'cloud' ? cloudEdition : nodeEdition;
