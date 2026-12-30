import { useCallback, useState } from 'react';

export type Theme = 'light' | 'dark';

const STORAGE_KEY = 'sr-theme';

/**
 * The theme switch. The theme itself is the token set (DESIGN rule 1):
 * flipping data-theme on <html> swaps every CSS variable at once, so no
 * component ever re-renders for a theme change. The choice persists in
 * localStorage, as the retired theme button did.
 */
export function useTheme() {
  const [theme, setTheme] = useState<Theme>(() =>
    typeof document !== 'undefined' && document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light',
  );
  const toggle = useCallback(() => {
    setTheme((prev) => {
      const next: Theme = prev === 'dark' ? 'light' : 'dark';
      document.documentElement.dataset.theme = next;
      try {
        localStorage.setItem(STORAGE_KEY, next);
      } catch {
        // Storage unavailable (private mode): the theme still applies
        // for this session.
      }
      return next;
    });
  }, []);
  return { theme, toggle };
}
