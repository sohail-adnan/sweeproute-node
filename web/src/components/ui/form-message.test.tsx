import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { FormMessage } from './form-message';

describe('FormMessage', () => {
  it('renders nothing before the first answer', () => {
    const { container } = render(<FormMessage msg="" failed={false} />);
    expect(container).toBeEmptyDOMElement();
  });

  it('shows a success as a status line', () => {
    render(<FormMessage msg="Saved." failed={false} />);
    expect(screen.getByRole('status')).toHaveTextContent('Saved.');
  });

  it('shows a failure as a bold alert', () => {
    render(<FormMessage msg="Refused." failed />);
    const line = screen.getByRole('alert');
    expect(line).toHaveTextContent('Refused.');
    expect(line.className).toContain('text-danger');
  });
});
