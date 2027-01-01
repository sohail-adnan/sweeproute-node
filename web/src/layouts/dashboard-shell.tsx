import { useState } from 'react';
import { Link, Outlet, useLocation, useNavigate } from 'react-router-dom';
import { BottomNav } from '../components/shell/bottom-nav';
import { NavLinks } from '../components/shell/nav-links';
import { TopBar } from '../components/shell/top-bar';
import { Button } from '../components/ui/button';
import { text } from '../config/text';
import { edition, routeForPath } from '../editions';
import { api } from '../lib/api/client';
import { clearCloudSession } from '../lib/api/cloud-session';
import { useOverview } from '../lib/api/hooks';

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

  return (
    <nav aria-label={text.shell.sectionTrail} className="mb-4 border-b border-line pb-3">
      <ol className="flex flex-wrap items-center gap-2 text-sm">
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
      </ol>
    </nav>
  );
}

// Layout 1 of 6 (DESIGN rule 2): the dashboard shell — the PR 316 shell
// reproduced as a framework layout. Topbar, left rail (brand, signed-in
// user, grouped nav, log out), main outlet, mobile bottom nav and menu
// sheet. Every signed-in page renders inside this; no page builds its
// own frame.
export function DashboardShell() {
  const [sheetOpen, setSheetOpen] = useState(false);
  const navigate = useNavigate();
  const overview = useOverview();
  const user = overview.data?.user;

  // Log out (story U1): one button, one session system per edition.
  // Node: the server logout revokes the whole refresh family.
  // Cloud: the session is the in-memory admin token, so clearing it
  // is the logout — there is no server session to revoke.
  const onLogout = () => {
    if (edition.name === 'cloud') {
      clearCloudSession();
    } else {
      void api.post('/api/auth/logout').catch(() => undefined);
    }
    navigate('/login');
  };

  return (
    <div className="flex min-h-screen flex-col">
      <TopBar user={user} onLogout={onLogout} />
      <div className="mx-auto flex w-full max-w-shell flex-1 items-stretch">
        <aside
          aria-label={text.shell.operatorMenu}
          className="sticky top-0 hidden h-screen w-rail flex-none flex-col overflow-y-auto border-r border-line bg-panel px-4 py-5 rail:flex"
        >
          <div className="mb-4 flex items-center gap-3">
            <span
              aria-hidden="true"
              className="flex h-9 w-9 flex-none items-center justify-center rounded-lg bg-accent text-base font-extrabold text-on-accent"
            >
              {text.brand.mark}
            </span>
            <span className="flex flex-col leading-tight">
              <strong>{text.brand.name}</strong>
              <span className="text-xs text-muted">{edition.environmentLabel}</span>
            </span>
          </div>
          <p className="mb-2 text-sm text-muted wrap-anywhere">{user?.email ?? text.shell.signedIn}</p>
          <NavLinks />
          <div className="mt-auto pt-5">
            <Button variant="danger" className="w-full" onClick={onLogout}>
              {text.shell.logout}
            </Button>
          </div>
        </aside>
        <main className="min-w-0 flex-1 px-4 pb-24 pt-5 rail:pb-10">
          <SectionHeader />
          <Outlet />
        </main>
      </div>
      <BottomNav onMenu={() => setSheetOpen(true)} />
      {sheetOpen ? (
        <div
          role="dialog"
          aria-label={text.shell.allMenuItems}
          className="pb-safe fixed inset-x-0 bottom-0 z-40 max-h-screen overflow-y-auto rounded-t-sheet border-t-2 border-line bg-panel p-4"
        >
          <div className="mb-2 flex items-center justify-between">
            <h2>{text.shell.menu}</h2>
            <Button size="sm" variant="ghost" onClick={() => setSheetOpen(false)}>
              {text.shell.close}
            </Button>
          </div>
          <NavLinks onNavigate={() => setSheetOpen(false)} />
          <Button variant="danger" className="mt-4 w-full" onClick={onLogout}>
            {text.shell.logout}
          </Button>
        </div>
      ) : null}
    </div>
  );
}
