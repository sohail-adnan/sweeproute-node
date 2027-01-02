import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { CheckoutPage } from './checkout-page';

// Defect C-2: the standalone layout's header subtitle is the active
// edition's own label from the central edition config — the same
// source main.tsx takes the document title from. It used to read the
// shared text table's brand subtitle (the node edition's label), so
// the cloud edition's login screen introduced itself as the operator
// node. These tests render the layout under each edition config —
// the editions module mock below swaps which config its `edition`
// export resolves to, the way the VITE_EDITION build flag does —
// and pin each edition to its own label and never the other's.
const activeEdition = vi.hoisted(() => ({ name: 'node' as 'node' | 'cloud' }));

vi.mock('../editions', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../editions')>();
  return {
    ...actual,
    get edition() {
      return activeEdition.name === 'cloud' ? actual.cloudEdition : actual.nodeEdition;
    },
  };
});

describe('CheckoutPage header subtitle (defect C-2)', () => {
  it('shows the node label under the node edition config, and not the cloud label', () => {
    activeEdition.name = 'node';
    render(
      <CheckoutPage>
        <p>Standalone screen</p>
      </CheckoutPage>,
    );
    expect(screen.getByText('Operator node')).toBeInTheDocument();
    expect(screen.queryByText('Cloud console')).not.toBeInTheDocument();
  });

  it('shows the cloud label under the cloud edition config, and not the node label', () => {
    activeEdition.name = 'cloud';
    render(
      <CheckoutPage>
        <p>Standalone screen</p>
      </CheckoutPage>,
    );
    expect(screen.getByText('Cloud console')).toBeInTheDocument();
    expect(screen.queryByText('Operator node')).not.toBeInTheDocument();
  });
});
