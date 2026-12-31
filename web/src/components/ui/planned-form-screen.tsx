import type { FormEvent, ReactNode } from 'react';
import { PageHead } from './page-head';
import { Panel, PlannedPanel } from './panel';

// The planned-state form screen (Gate 6 fix round for story C3):
// the scaffold the cloud operator-control screens share — a page
// head, the honest planned-state panel for the surface that has no
// read route yet, and one action panel holding a single form. The
// form's fields, submit button and outcome line are the screen's
// own children; all wording arrives via props (rule 4).
export interface PlannedFormScreenProps {
  title: string;
  sub: string;
  viewTitle: string;
  viewLine: string;
  panelTitle: string;
  panelSub: string;
  onSubmit: (event: FormEvent) => void;
  children: ReactNode;
}

export function PlannedFormScreen({
  title,
  sub,
  viewTitle,
  viewLine,
  panelTitle,
  panelSub,
  onSubmit,
  children,
}: PlannedFormScreenProps) {
  return (
    <>
      <PageHead title={title} sub={sub} />
      <PlannedPanel title={viewTitle} line={viewLine} />
      <Panel title={panelTitle} sub={panelSub}>
        <form onSubmit={onSubmit}>{children}</form>
      </Panel>
    </>
  );
}
