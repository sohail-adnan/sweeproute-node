import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { RouterProvider } from 'react-router-dom';
import './theme/tokens.css';
import './index.css';
import { router } from './router';

// Theme init before first paint: the stored choice wins, the default
// is light — as the retired shell behaved. The theme is the token set;
// this only picks which token block applies (DESIGN rule 1).
try {
  const stored = localStorage.getItem('sr-theme');
  if (stored === 'dark' || stored === 'light') {
    document.documentElement.dataset.theme = stored;
  }
} catch {
  // Storage unavailable: keep the default light theme.
}

const queryClient = new QueryClient();

createRoot(document.getElementById('root') as HTMLElement).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </StrictMode>,
);
