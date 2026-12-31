import { NavLink } from 'react-router-dom';
import { hasNavPermission } from '../../config/nav';
import { text } from '../../config/text';
import { edition } from '../../editions';
import { useRbacMe } from '../../lib/api/hooks';
import { cn } from '../../lib/utils';

// The mobile bottom nav: the edition's fixed entries (four on the
// node edition, from the retired shell) plus the Menu button that
// opens the full menu sheet. Short labels live in the text module,
// as they differ from the rail labels. Since story U0 the entries
// and the page lookup come from the active edition's registry.
const SHORT_LABELS: Record<string, string> = {
  overview: text.shell.bottomNav.overview,
  merchants: text.shell.bottomNav.merchants,
  invoices: text.shell.bottomNav.invoices,
  'api-keys': text.shell.bottomNav.connect,
};

export interface BottomNavProps {
  onMenu: () => void;
}

export function BottomNav({ onMenu }: BottomNavProps) {
  const meQ = useRbacMe();
  const granted = meQ.data?.permissions;

  return (
    <nav aria-label={text.shell.mainMenu} className="pb-safe fixed inset-x-0 bottom-0 z-30 flex border-t border-line bg-panel rail:hidden">
      {edition.bottomNavIds.map((id) => {
        const p = edition.pageById(id);
        if (!hasNavPermission(granted, p.permission)) return null;
        return (
          <NavLink
            key={id}
            to={p.path}
            className={({ isActive }) =>
              cn('flex-1 px-1 py-3 text-center text-xs font-extrabold', isActive ? 'text-accent-ink' : 'text-muted')
            }
          >
            {SHORT_LABELS[id] ?? p.label}
          </NavLink>
        );
      })}
      <button type="button" onClick={onMenu} className="flex-1 cursor-pointer px-1 py-3 text-xs font-extrabold text-muted">
        {text.shell.menu}
      </button>
    </nav>
  );
}
