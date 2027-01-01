import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { QueryContent, TitledQueryContent } from './query-content';

// Micro-interaction 1 (skeleton handoff): the shared query-content
// wrappers show the shared skeleton while loading and crossfade to
// the real content, so screens using them inherit the interaction.
describe('QueryContent skeleton handoff (micro-interaction 1)', () => {
  it('shows the skeleton, not a loading line, while loading', () => {
    const { container } = render(
      <QueryContent loading loadingMessage="Loading invoices…" error={null}>
        <p>Real content</p>
      </QueryContent>,
    );
    expect(screen.getByRole('status', { name: 'Loading invoices…' })).toHaveAttribute('aria-busy', 'true');
    expect(screen.queryByText('Real content')).not.toBeInTheDocument();
    expect(container.querySelector('.skeleton-crossfade')).not.toBeInTheDocument();
  });

  it('crossfades to the real content once loaded', () => {
    const { container } = render(
      <QueryContent loading={false} loadingMessage="Loading invoices…" error={null}>
        <p>Real content</p>
      </QueryContent>,
    );
    expect(screen.getByText('Real content')).toBeInTheDocument();
    expect(container.querySelector('.skeleton-crossfade')).toBeInTheDocument();
  });

  it('titled wrapper hands off the same way', () => {
    render(
      <TitledQueryContent
        query={{ isLoading: true, isError: false, error: null }}
        loadingMessage="Loading members…"
        errorTitle="Failed"
      >
        <p>Members</p>
      </TitledQueryContent>,
    );
    expect(screen.getByRole('status', { name: 'Loading members…' })).toBeInTheDocument();
    expect(screen.queryByText('Members')).not.toBeInTheDocument();
  });
});
