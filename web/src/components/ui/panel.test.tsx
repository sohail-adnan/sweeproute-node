import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Panel } from './panel';

describe('Panel', () => {
  it('renders title, subtitle and children', () => {
    render(
      <Panel title="This node" sub="Details">
        <p>Body content</p>
      </Panel>,
    );
    expect(screen.getByRole('heading', { name: 'This node' })).toBeInTheDocument();
    expect(screen.getByText('Details')).toBeInTheDocument();
    expect(screen.getByText('Body content')).toBeInTheDocument();
  });
});
