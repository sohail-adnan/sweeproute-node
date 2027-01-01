import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it } from 'vitest';
import { CloudHomePage } from './cloud-home-page';

// The cloud edition's home (story U0): the shared shell's cloud
// console home. It names the edition plainly, links the active
// C-story screens from the cloud route registry and lists the
// remaining planned screens — it does not borrow a node page and
// does not fake a working screen.
describe('CloudHomePage', () => {
  function renderHome() {
    return render(
      <MemoryRouter>
        <CloudHomePage />
      </MemoryRouter>,
    );
  }

  it('renders the console title and the architecture line', () => {
    renderHome();
    expect(screen.getByRole('heading', { name: 'Cloud console' })).toBeInTheDocument();
    expect(screen.getByText(/holds no money, no merchant data/)).toBeInTheDocument();
  });

  it('lists no planned C-story screen: every C-story screen is built and active', () => {
    renderHome();
    expect(screen.queryByText('Planned')).not.toBeInTheDocument();
    expect(screen.queryByText(/Story C[1-6]/)).not.toBeInTheDocument();
  });

  it('links the active C1 screens without planned badges', () => {
    renderHome();
    expect(screen.getByRole('link', { name: 'Operators' })).toHaveAttribute('href', '/operators');
    expect(screen.queryByText('Story C1')).not.toBeInTheDocument();
  });

  it('does not list the active C4 screens as planned', () => {
    renderHome();
    expect(screen.getByRole('link', { name: 'Deployments' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Policies' })).toBeInTheDocument();
    expect(screen.queryByText('Story C4')).not.toBeInTheDocument();
  });

  it('does not list the active C2 screen as planned', () => {
    renderHome();
    expect(screen.getByRole('link', { name: 'Scoped keys' })).toBeInTheDocument();
    expect(screen.queryByText('Story C2')).not.toBeInTheDocument();
  });

  it('links the active C3 screens without planned badges', () => {
    renderHome();
    for (const title of ['Region switches', 'Signed config', 'Licence']) {
      expect(screen.getByRole('link', { name: title })).toBeInTheDocument();
    }
    expect(screen.queryByText('Story C3')).not.toBeInTheDocument();
  });

  it('does not list the active C5 screen as planned', () => {
    renderHome();
    expect(screen.getByRole('link', { name: 'Audit log' })).toBeInTheDocument();
    expect(screen.queryByText('Story C5')).not.toBeInTheDocument();
  });

  it('links the active C6 screen without a planned badge', () => {
    renderHome();
    expect(screen.getByRole('link', { name: 'Secret status' })).toBeInTheDocument();
    expect(screen.queryByText('Story C6')).not.toBeInTheDocument();
  });
});
