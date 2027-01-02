import { text } from '../../config/text';
import { edition } from '../../editions';

// The brand lockup — mark, product name and the active edition's own
// label — shared by the three frames that carry it: the dashboard
// rail, the shell top bar and the standalone (checkout) layout. The
// subtitle is the edition's label from the central edition config,
// the same source main.tsx takes the document title from (defect
// C-2: the standalone layout used to read the shared text table's
// brand subtitle — the node edition's label — so the cloud login
// introduced itself as the operator node). Each frame keeps its own
// sizing through the two class props; the wording has one home here.
export interface BrandLockupProps {
  markClassName: string;
  labelClassName: string;
}

export function BrandLockup({ markClassName, labelClassName }: BrandLockupProps) {
  return (
    <>
      <span aria-hidden="true" className={markClassName}>
        {text.brand.mark}
      </span>
      <span className="flex flex-col leading-tight">
        <strong>{text.brand.name}</strong>
        <span className={labelClassName}>{edition.environmentLabel}</span>
      </span>
    </>
  );
}
