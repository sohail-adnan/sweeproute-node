import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { ReadState } from './read-state';

describe('ReadState', () => {
  it('renders the skeleton handoff while a read is in flight (micro-interaction 1)', () => {
    render(<ReadState status="loading" loadingText="Loading the rows…" loadFailedText="Could not load: {message}" />);
    expect(screen.getByRole('status', { name: 'Loading the rows…' })).toHaveAttribute('aria-busy', 'true');
  });

  it('renders a refusal with the server’s own message', () => {
    render(
      <ReadState
        status="error"
        loadingText="Loading the rows…"
        loadFailedText="Could not load: {message}"
        errorMessage="admin credential invalid"
      />,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Could not load: admin credential invalid');
  });

  it('renders nothing when the read is ready', () => {
    const { container } = render(
      <ReadState status="ready" loadingText="Loading the rows…" loadFailedText="Could not load: {message}" />,
    );
    expect(container).toBeEmptyDOMElement();
  });
});
