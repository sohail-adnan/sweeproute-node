// The edition types (story U0 — one codebase, two editions). An
// edition is build configuration, never a fork: the shell, the
// component library, the typed client and the one token source
// (src/theme/tokens.json) are shared, and each edition only declares
// its name, title, environment label, API base path, router
// basename and route set.

import type { NavGroup, NavPermission, PageDef } from '../config/nav';

export type EditionName = 'node' | 'cloud';

/** active: the route is registered in this edition's router.
 *  planned: the route is named for a later story and is NOT
 *  registered — it never points at another edition's screen.
 *  excluded: the screen deliberately does NOT exist in this
 *  edition because the edition's backend cannot serve it; the
 *  entry must carry the reason in `exclusion` (story U1: cloud
 *  sign-up and password reset). Never registered, never faked. */
export type RouteStatus = 'active' | 'planned' | 'excluded';

/** shell: rendered inside the dashboard shell. standalone: rendered
 *  in the standalone (checkout) layout, outside the shell. */
export type RouteLayout = 'shell' | 'standalone';

/** One row of an edition's route registry — the data the GATE-4
 *  route-coverage check consumes. Hand-maintained per edition
 *  (src/editions/node.ts, src/editions/cloud.ts), following the
 *  registry shape the unified-front-end story set names. */
export interface RouteEntry {
  id: string;
  path: string;
  label: string;
  title: string;
  group: string;
  status: RouteStatus;
  story: string;
  layout: RouteLayout;
  /** Casbin (resource, action) required to surface this route in nav. */
  permission?: NavPermission;
  /** Why the screen is absent; required when status is 'excluded'. */
  exclusion?: string;
  /** The parent list for a routed child page. */
  parentId?: string;
}

/** A section is derived from one edition's navigation groups and child routes. */
export interface SectionDef {
  id: string;
  label: string;
  homeId: string;
  pages: PageDef[];
}

export interface EditionConfig {
  name: EditionName;
  /** The document title for this edition's build. */
  title: string;
  /** The environment label the shared shell shows next to the brand. */
  environmentLabel: string;
  /** The base path the shared typed client is pointed at. Both
   *  editions are served same-origin with their API today, so both
   *  declare '/api'; the value lives here so a future split changes
   *  configuration, not code. */
  apiBasePath: string;
  /** The mount path the router is based at (React Router's
   *  `basename` option): the node edition is served at its origin
   *  root ('/'), and the cloud edition is served by its Worker
   *  under '/admin' (defect C-1). Page routes are declared without
   *  the prefix; the router strips it when matching and adds it
   *  back to every link and navigation. API fetch paths are
   *  unaffected — they stay absolute from the origin root. */
  basename: string;
  /** This edition's route registry (active and planned routes). */
  routes: RouteEntry[];
  /** The navigation groups the shared shell renders for this edition. */
  navGroups: NavGroup[];
  /** The sections derived from this edition's navigation registry. */
  sections: SectionDef[];
  /** The fixed entries of the mobile bottom nav, by page id. */
  bottomNavIds: readonly string[];
  /** Look a page up by id within this edition's own registry. */
  pageById: (id: string) => PageDef;
}

/** An edition registry before its shared section derivation is applied. */
export type EditionConfigBase = Omit<EditionConfig, 'sections'>;
