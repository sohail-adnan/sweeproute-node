// The screen registration loader (packet REG-SPLIT). Every file in
// this folder registers one screen; the router builds its route
// table from the active edition's registry and takes each screen's
// element from here, so a new screen adds one file in this folder
// (plus its registry and nav entries) and edits no shared file.
// Registrations are tiny and load eagerly; the screen components
// themselves stay lazy through React.lazy inside each registration,
// so every screen keeps its own bundle chunk.
import type { ReactNode } from 'react';
import { edition } from '../editions';
import type { ScreenRegistration } from './types';

const modules = import.meta.glob<{ registration: ScreenRegistration }>('./*.tsx', {
  eager: true,
});

/** Every registration in the folder, both editions included. The
 *  router consumes the current edition's view through
 *  screenElement(); the full list exists for the consistency test. */
export const registrations: readonly ScreenRegistration[] = Object.values(modules).map(
  (m) => m.registration,
);

const byId = new Map<string, ScreenRegistration>();
for (const reg of registrations) {
  if (reg.edition && reg.edition !== edition.name) continue;
  byId.set(reg.id, reg);
}

/** The element registered for a screen id in this edition, or
 *  undefined when the screen has no registration (today the two
 *  planned placeholders, which the router renders as placeholders,
 *  exactly as before the split). */
export function screenElement(id: string): ReactNode | undefined {
  return byId.get(id)?.element;
}
