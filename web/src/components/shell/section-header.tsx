import { Link, useLocation } from 'react-router-dom';
import { text } from '../../config/text';
import { edition, routeForPath } from '../../editions';

// The section trail (story S1): above every signed-in page, the
// section home link, the parent list link for a routed child page,
// and the current page title — the shell's breadcrumb, homed with
// the other shell pieces (bottom nav, nav links, top bar).
export function SectionHeader() {
  const { pathname } = useLocation();
  const currentRoute = routeForPath(edition, pathname);
  if (!currentRoute) return null;

  const section = edition.sections.find((candidate) =>
    candidate.pages.some((page) => page.id === currentRoute.id),
  );
  if (!section) return null;

  const homePage = edition.pageById(section.homeId);
  const parentPage = currentRoute.parentId ? edition.pageById(currentRoute.parentId) : undefined;

  // On the section home itself, when the page's label is the section
  // label, the two trail segments would be identical — render one
  // segment, the section name as the current page, not a link.
  const isHomeWithSectionLabel =
    currentRoute.id === section.homeId && currentRoute.label === section.label;

  return (
    <nav aria-label={text.shell.sectionTrail} className="mb-4 border-b border-line pb-3">
      <ol className="flex flex-wrap items-center gap-2 text-sm">
        {isHomeWithSectionLabel ? (
          <li aria-current="page" className="text-ink">{section.label}</li>
        ) : (
          <>
        <li>
          <Link className="font-bold text-accent-ink hover:underline" to={homePage.path}>
            {section.label}
          </Link>
        </li>
        {parentPage ? (
          <>
            <li aria-hidden="true" className="text-muted">›</li>
            <li>
              <Link className="font-bold text-accent-ink hover:underline" to={parentPage.path}>
                {parentPage.label}
              </Link>
            </li>
          </>
        ) : null}
        <li aria-hidden="true" className="text-muted">›</li>
        <li aria-current="page" className="text-ink">{currentRoute.title}</li>
          </>
        )}
      </ol>
    </nav>
  );
}
