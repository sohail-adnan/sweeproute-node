import { render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { describe, expect, it } from 'vitest';
import { text } from '../config/text';
import { NotFoundPage } from './not-found-page';

// Defect WA-1: the designed not-found screen. Rendered through a
// catch-all route exactly as the app's router registers it, once
// per edition shape: the node edition has no basename, so the
// return link points at the root; the cloud edition is mounted
// under /admin, and React Router adds that basename to the same
// Link, so the return link points at the cloud home route.
function renderNotFound(basename?: string) {
  return render(
    <MemoryRouter basename={basename} initialEntries={[`${basename ?? ''}/no-such-page`]}>
      <Routes>
        <Route path="*" element={<NotFoundPage />} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('NotFoundPage', () => {
  it('renders the designed message and a root return link on the node edition', () => {
    renderNotFound();
    expect(screen.getByRole('heading', { name: text.notFound.title })).toBeInTheDocument();
    expect(screen.getByText(text.notFound.body)).toBeInTheDocument();
    expect(screen.queryByText(/Unexpected Application Error/)).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: text.notFound.actions.home })).toHaveAttribute(
      'href',
      '/',
    );
  });

  it('renders the designed message and a basename-aware return link on the cloud edition', () => {
    renderNotFound('/admin');
    expect(screen.getByRole('heading', { name: text.notFound.title })).toBeInTheDocument();
    expect(screen.getByText(text.notFound.body)).toBeInTheDocument();
    expect(screen.queryByText(/Unexpected Application Error/)).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: text.notFound.actions.home })).toHaveAttribute(
      'href',
      '/admin',
    );
  });
});
