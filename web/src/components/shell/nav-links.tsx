import { NavLink, useLocation } from 'react-router-dom';
import { hasNavPermission } from '../../config/nav';
import { text } from '../../config/text';
import { edition, routeForPath } from '../../editions';
import { useRbacMe } from '../../lib/api/hooks';
import { cn } from '../../lib/utils';

// The grouped navigation, rendered identically into the left rail and
// the mobile menu sheet — one registry, two renderings, as the
// retired buildNav() did. Since story U0 the registry is the active
// edition's (src/editions/): the shell renders what the edition
// registers and stays edition-blind itself. A page the edition marks
// planned has no route yet, so it renders as a labelled entry with
// the planned badge, never as a link to nowhere.
// Story MT-3: entries carrying a Casbin permission are filtered by the
// caller's effective permissions from GET /api/rbac/me (presentation only).
export interface NavLinksProps {
  onNavigate?: () => void;
}

export function NavLinks({ onNavigate }: NavLinksProps) {
  const { pathname } = useLocation();
  const currentRoute = routeForPath(edition, pathname);
  const needsPermissions = edition.navGroups.some((g) => g.pages.some((p) => Boolean(p.permission)));
  const meQ = useRbacMe();
  const granted = needsPermissions ? meQ.data?.permissions : undefined;

  return (
    <div>
      {edition.navGroups.map((group) => {
        const visiblePages = group.pages.filter((p) => hasNavPermission(granted, p.permission));
        if (visiblePages.length === 0) return null;
        const section = edition.sections.find((candidate) => candidate.id === group.id);
        const homePage = visiblePages.find(
          (page) => page.id === section?.homeId && page.status !== 'planned',
        );
        // When the home page's own label is the section label, the
        // section link above already is that page's link (same label,
        // same target), so the home page's own row is not rendered —
        // one link per page, never two identical adjacent links.
        const homeIsSectionLink = Boolean(homePage && homePage.label === group.label);
        const listedPages = homeIsSectionLink
          ? visiblePages.filter((page) => page.id !== homePage?.id)
          : visiblePages;
        const sectionIsActive = Boolean(
          section && currentRoute && section.pages.some((page) => page.id === currentRoute.id),
        );
        const sectionClassName = cn(
          'mb-1 mt-5 block w-full rounded-sm border-l-2 px-3 py-2 text-left text-xs font-extrabold first:mt-0',
          sectionIsActive
            ? 'border-accent bg-pill text-accent-ink'
            : 'border-transparent text-muted',
        );
        return (
          <div key={group.id}>
            {homePage ? (
              <NavLink
                to={homePage.path}
                end
                onClick={onNavigate}
                className={cn(sectionClassName, 'hover:bg-pill hover:text-ink')}
              >
                {group.label}
              </NavLink>
            ) : (
              <p className={sectionClassName} aria-current={sectionIsActive ? 'location' : undefined}>
                {group.label}
              </p>
            )}
            {listedPages.map((p) =>
              p.status === 'planned' ? (
                <span
                  key={p.id}
                  aria-disabled="true"
                  title={p.plannedReason}
                  className="flex w-full items-center justify-between gap-2 rounded-sm border-l-2 border-transparent px-3 py-2 text-left text-sm text-muted"
                >
                  {p.label}
                  <span className="whitespace-nowrap rounded-full bg-warn-bg px-2 py-0.5 text-xs font-extrabold text-warn">
                    {text.status.planned}
                  </span>
                </span>
              ) : (
                <NavLink
                  key={p.id}
                  to={p.path}
                  onClick={onNavigate}
                  className={({ isActive }) =>
                    cn(
                      'block w-full rounded-sm border-l-2 px-3 py-2 text-left text-sm',
                      isActive
                        ? 'border-accent bg-pill font-extrabold text-accent-ink'
                        : 'border-transparent text-muted hover:bg-pill hover:text-ink',
                    )
                  }
                >
                  {p.label}
                </NavLink>
              ),
            )}
          </div>
        );
      })}
    </div>
  );
}
