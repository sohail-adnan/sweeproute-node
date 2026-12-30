import { NavLink } from 'react-router-dom';
import { NAV_GROUPS } from '../../config/nav';
import { cn } from '../../lib/utils';

// The grouped navigation, rendered identically into the left rail and
// the mobile menu sheet — one registry (config/nav.ts), two renderings,
// as the retired buildNav() did.
export interface NavLinksProps {
  onNavigate?: () => void;
}

export function NavLinks({ onNavigate }: NavLinksProps) {
  return (
    <div>
      {NAV_GROUPS.map((group) => (
        <div key={group.label}>
          <p className="mb-1 mt-5 text-xs font-extrabold uppercase tracking-widest text-muted first:mt-0">
            {group.label}
          </p>
          {group.pages.map((p) => (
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
          ))}
        </div>
      ))}
    </div>
  );
}
