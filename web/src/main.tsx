import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { RouterProvider } from 'react-router-dom';
import './theme/tokens.css';
import './index.css';
import { edition } from './editions';
import { router } from './router';

// The document title is the active edition's (story U0): the node
// edition keeps the title index.html has always carried; the cloud
// edition names the cloud console.
document.title = edition.title;

// Theme init before first paint, exactly as the retired shell behaved:
// the sr-theme cookie wins, then the system preference, then light.
// The theme is the token set; this only picks which token block
// applies (DESIGN rule 1).
function initialTheme(): 'light' | 'dark' {
  let theme: string | null = null;
  for (const part of document.cookie.split(';')) {
    const eq = part.indexOf('=');
    if (eq > 0 && part.slice(0, eq).trim() === 'sr-theme') {
      theme = part.slice(eq + 1).trim();
    }
  }
  if (theme !== 'dark' && theme !== 'light') {
    theme =
      window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
  }
  return theme === 'dark' ? 'dark' : 'light';
}
document.documentElement.dataset.theme = initialTheme();

const queryClient = new QueryClient();

createRoot(document.getElementById('root') as HTMLElement).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </StrictMode>,
);
