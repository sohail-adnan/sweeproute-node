// Registration consistency (packet REG-SPLIT). The edition
// registries stay the record of which routes are active per edition;
// the registrations in this folder bind each screen id to its
// element. These tests fail when the two drift: a registration whose
// path or layout disagrees with a registry entry of the same id, a
// duplicate registration for one id and edition, or an active routed
// screen with no registration (the two planned placeholders are the
// only active routes allowed to have none — they render the honest
// placeholder, exactly as before the split).
import { createElement } from 'react';
import { render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it } from 'vitest';
import { cloudEdition, nodeEdition, type EditionConfig } from '../editions';
import { SectionHeader } from '../components/shell/section-header';
import { registrations } from './index';

const PLACEHOLDER_IDS = new Set(['merchant-view']);

function editionsCarrying(id: string): EditionConfig[] {
  return [nodeEdition, cloudEdition].filter((e) => e.routes.some((r) => r.id === id));
}

describe('screen registrations', () => {
  it('share an id only across the two editions of the login screen', () => {
    const counts = new Map<string, number>();
    for (const registration of registrations) {
      counts.set(registration.id, (counts.get(registration.id) ?? 0) + 1);
    }
    const duplicated = [...counts.entries()].filter(([, n]) => n > 1);
    expect(duplicated).toEqual([['login', 2]]);
  });

  it('has no duplicate registration for one id and edition scope', () => {
    const seen = new Set<string>();
    for (const reg of registrations) {
      const key = `${reg.id}@${reg.edition ?? 'both'}`;
      expect(seen.has(key), `duplicate registration ${key}`).toBe(false);
      seen.add(key);
    }
  });

  it('agrees with the edition registries on path and layout', () => {
    for (const reg of registrations) {
      for (const ed of editionsCarrying(reg.id)) {
        if (reg.edition && reg.edition !== ed.name) continue;
        const entry = ed.routes.find((r) => r.id === reg.id);
        expect(entry, `${reg.id} missing from the ${ed.name} registry`).toBeDefined();
        expect(reg.path, `${reg.id} path drifted from the ${ed.name} registry`).toBe(entry?.path);
        expect(reg.layout, `${reg.id} layout drifted from the ${ed.name} registry`).toBe(
          entry?.layout,
        );
      }
    }
  });

  it('covers every active routed screen in both editions', () => {
    for (const ed of [nodeEdition, cloudEdition]) {
      for (const entry of ed.routes) {
        if (entry.status !== 'active') continue;
        if (PLACEHOLDER_IDS.has(entry.id)) continue;
        const reg = registrations.find(
          (r) => r.id === entry.id && (!r.edition || r.edition === ed.name),
        );
        expect(reg, `${ed.name} route ${entry.id} has no registration`).toBeDefined();
      }
    }
  });
});

describe('section header', () => {
  function renderTrail(path: string) {
    return render(
      createElement(
        MemoryRouter,
        { initialEntries: [path] },
        createElement(SectionHeader),
      ),
    );
  }

  it('renders a single trail segment on the home whose label is the section label', () => {
    renderTrail('/');
    const trail = screen.getByRole('navigation', { name: 'Section trail' });
    expect(within(trail).queryByRole('link')).not.toBeInTheDocument();
    expect(within(trail).getAllByRole('listitem')).toHaveLength(1);
    expect(within(trail).getByText('Overview')).toHaveAttribute('aria-current', 'page');
  });

  it('renders the section and page trail for a normal page', () => {
    renderTrail('/invoices');
    const trail = screen.getByRole('navigation', { name: 'Section trail' });
    expect(within(trail).getByRole('link', { name: 'Money' })).toHaveAttribute('href', '/invoices');
    expect(within(trail).getByText('Invoices')).toHaveAttribute('aria-current', 'page');
  });

  it('renders the section, parent and child trail for a detail page', () => {
    renderTrail('/projects/project-1');
    const trail = screen.getByRole('navigation', { name: 'Section trail' });
    expect(within(trail).getByRole('link', { name: 'Projects' })).toHaveAttribute(
      'href',
      '/projects',
    );
    expect(within(trail).getByRole('link', { name: 'All projects' })).toHaveAttribute(
      'href',
      '/projects',
    );
    expect(within(trail).getByText('Project detail')).toHaveAttribute('aria-current', 'page');
  });
});
