import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { CloudHomePage } from './cloud-home-page';

// The cloud edition's home (story U0): the shared shell's one active
// cloud screen tonight. It names the edition plainly and lists the
// C-story screens from the cloud route registry as planned — it
// does not borrow a node page and does not fake a working screen.
describe('CloudHomePage', () => {
  it('renders the console title and the architecture line', () => {
    render(<CloudHomePage />);
    expect(screen.getByRole('heading', { name: 'Cloud console' })).toBeInTheDocument();
    expect(screen.getByText(/holds no money, no merchant data/)).toBeInTheDocument();
  });

  it('lists every planned C-story screen with its story id and a planned badge', () => {
    render(<CloudHomePage />);
    for (const title of ['Operators']) {
      expect(screen.getByText(title)).toBeInTheDocument();
    }
    expect(screen.getByText('Story C1')).toBeInTheDocument();
    expect(screen.getAllByText('Planned')).toHaveLength(1);
  });

  it('does not list the active C4 screens as planned', () => {
    render(<CloudHomePage />);
    expect(screen.queryByText('Deployments')).not.toBeInTheDocument();
    expect(screen.queryByText('Policies')).not.toBeInTheDocument();
    expect(screen.queryByText('Story C4')).not.toBeInTheDocument();
  });

  it('does not list the active C2 screen as planned', () => {
    render(<CloudHomePage />);
    expect(screen.queryByText('Scoped keys')).not.toBeInTheDocument();
    expect(screen.queryByText('Story C2')).not.toBeInTheDocument();
  });

  it('does not list the active C3 screens as planned', () => {
    render(<CloudHomePage />);
    expect(screen.queryByText('Region switches')).not.toBeInTheDocument();
    expect(screen.queryByText('Signed config')).not.toBeInTheDocument();
    expect(screen.queryByText('Licence')).not.toBeInTheDocument();
    expect(screen.queryByText('Story C3')).not.toBeInTheDocument();
  });

  it('does not list the active C5 screen as planned', () => {
    render(<CloudHomePage />);
    expect(screen.queryByText('Audit log')).not.toBeInTheDocument();
    expect(screen.queryByText('Story C5')).not.toBeInTheDocument();
  });

  it('does not list the active C6 screen as planned', () => {
    render(<CloudHomePage />);
    expect(screen.queryByText('Secret status')).not.toBeInTheDocument();
    expect(screen.queryByText('Story C6')).not.toBeInTheDocument();
  });
});
