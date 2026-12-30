import { useCallback, useState } from 'react';

export type Theme = 'light' | 'dark';

/**
 * The theme switch. The theme itself is the token set (DESIGN rule 1):
 * flipping data-theme on <html> swaps every CSS variable at once, so no
 * component ever re-renders for a theme change. The choice persists in
 * a plain cookie, exactly as the retired theme button did — browser
 * web storage is never used for anything in this app (the session
 * cookie is HttpOnly and server-held; a hard codebase rule).
 */
export function useTheme() {
  const [theme, setTheme] = useState<Theme>(() =>
    typeof document !== 'undefined' && document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light',
  );
  const toggle = useCallback(() => {
    setTheme((prev) => {
      const next: Theme = prev === 'dark' ? 'light' : 'dark';
      document.documentElement.dataset.theme = next;
      document.cookie =
        'sr-theme=' +
        next +
        '; Path=/; Max-Age=31536000; SameSite=Strict' +
        (window.location.protocol === 'https:' ? '; Secure' : '');
      return next;
    });
  }, []);
  return { theme, toggle };
}
