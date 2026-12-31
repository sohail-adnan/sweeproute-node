import type { ReactNode } from 'react';
import { EmptyState } from '../components/ui/empty-state';
import { SelectField } from '../components/ui/form-field';
import { LedgerRow } from '../components/ui/ledger-row';
import { ReadState } from '../components/ui/read-state';
import { fill, text } from '../config/text';
import type { FiatRailInstruction, FiatRailPayment, FiatRegionState, FiatRegionsResponse } from '../lib/api/types';
import { readStatus } from './wallet-registry-shared';

// Shared pieces of the Fiat rails console (story N5), in the
// wallet-registry-shared pattern: the served-state line every
// rail panel shares. A payment's state renders exactly as the
// node serves it, with one pinned rule on top: a state of
// fee_owed renders as held and owed — never as confirmed or
// settled — and a confirmed state renders with the confirmation
// source the node served for it. No fee is ever worked out here.

export { readStatus };

/** The state line of one served rail payment. */
export function PaymentState({ payment }: { payment: FiatRailPayment }) {
  const t = text.fiatRails.rail;
  if (payment.state === 'fee_owed') {
    return (
      <>
        <p className="text-sm font-bold text-danger">{fill(t.payment.state, { state: payment.state })}</p>
        <p className="text-sm text-muted">{t.payment.feeOwed}</p>
      </>
    );
  }
  return (
    <>
      <p className="text-sm text-muted">{fill(t.payment.state, { state: payment.state })}</p>
      {payment.state === 'confirmed' ? (
        <p className="text-sm text-muted">
          {fill(t.payment.confirmed, { source: payment.confirmationSource ?? '' })}
        </p>
      ) : null}
    </>
  );
}

/** One served rail payment: its identity line, its amount exactly
 *  as served (minor units), and its state line. */
export function PaymentView({ payment }: { payment: FiatRailPayment }) {
  const t = text.fiatRails.rail;
  return (
    <div className="border-b border-line py-3 last:border-b-0">
      <LedgerRow
        label={fill(t.payment.line, {
          invoiceId: payment.invoiceId,
          rail: payment.rail,
          scope: payment.accountScope,
        })}
      >
        {payment.amountMinor === null || payment.amountMinor === undefined
          ? ''
          : fill(t.payment.amount, { amount: String(payment.amountMinor), currency: payment.currency ?? '' })}
      </LedgerRow>
      <PaymentState payment={payment} />
    </div>
  );
}

/** The fields of one served instruction or registration answer,
 *  rendered as served: scalar fields as lines, a nested object
 *  (an instruction) one level deep. The QR SVG itself is served
 *  as markup for the payer's own page and is not re-rendered here;
 *  the payload string is the instruction. */
export function ServedFields({ value }: { value: Record<string, unknown> }) {
  const t = text.fiatRails.rail;
  const lines: { field: string; value: string }[] = [];
  for (const [field, raw] of Object.entries(value)) {
    if (field === 'qrSvg') continue;
    if (typeof raw === 'string' || typeof raw === 'number' || typeof raw === 'boolean') {
      lines.push({ field, value: String(raw) });
    } else if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
      for (const [inner, innerRaw] of Object.entries(raw as Record<string, unknown>)) {
        if (typeof innerRaw === 'string' || typeof innerRaw === 'number' || typeof innerRaw === 'boolean') {
          lines.push({ field: field + '.' + inner, value: String(innerRaw) });
        }
      }
    }
  }
  return (
    <>
      {lines.map((line) => (
        <p key={line.field} className="text-sm text-muted">
          {fill(t.instruction.servedField, { field: line.field, value: line.value })}
        </p>
      ))}
    </>
  );
}

/** A built instruction answer: the payload line when the rail
 *  serves one, its structured reference when it serves one, and
 *  every other served field. */
export function InstructionView({ instruction }: { instruction: FiatRailInstruction }) {
  const t = text.fiatRails.rail;
  return (
    <div>
      {instruction.payload ? (
        <p className="break-all text-sm">{fill(t.instruction.payload, { payload: instruction.payload })}</p>
      ) : null}
      {instruction.structuredReference ? (
        <MutedLine>{fill(t.instruction.reference, { reference: instruction.structuredReference })}</MutedLine>
      ) : null}
      <ServedFields value={instruction} />
    </div>
  );
}

/** One muted line of served text. */
export function MutedLine({ children }: { children: string }) {
  return <p className="text-sm text-muted">{children}</p>;
}

/** The loading / error / content gate every read in this section
 *  shares: while a read is in flight or failed, the section shows
 *  the state instead of its content. */
export function QueryGate({
  isLoading,
  isError,
  errorMessage,
  loadingText,
  children,
}: {
  isLoading: boolean;
  isError: boolean;
  errorMessage?: string;
  loadingText: string;
  children: ReactNode;
}) {
  if (isLoading) {
    return <p className="text-sm text-muted">{loadingText}</p>;
  }
  if (isError) {
    return (
      <ReadState status="error" loadingText={loadingText} errorMessage={errorMessage} loadFailedText={text.fiatRails.loadFailed} />
    );
  }
  return <>{children}</>;
}

/** The UPI scope picker: operator scope, or one merchant project. */
export function ProjectScopeSelect({
  projects,
  value,
  onChange,
}: {
  projects: { id: string; name: string }[];
  value: string;
  onChange: (value: string) => void;
}) {
  const t = text.fiatRails.upi;
  const selectOptions = [
    { value: '', label: t.noProjectOption },
    ...projects.map((project) => ({ value: project.id, label: project.name })),
  ];
  return (
    <SelectField
      label={t.projectLabel}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      options={selectOptions}
    />
  );
}

/** One region switch state, read-only: the region's name, its
 *  served on/off state and the source that decided it, exactly as
 *  the node's cloud-signed config surface served them. The console
 *  offers no edit control for a switch; editing lives in the cloud
 *  edition. */
export function RegionRow({ region }: { region: FiatRegionState }) {
  const t = text.fiatRails.regions;
  return (
    <LedgerRow label={fill(t.line, { region: region.region })}>
      {region.enabled ? t.on : t.off}
      {' · '}
      {fill(t.source, { source: region.source })}
    </LedgerRow>
  );
}

/** The region switches list: the read state of the regions read,
 *  the empty note when the node served no region states, and one
 *  read-only RegionRow per served state. */
export function RegionSwitchList({
  query,
}: {
  query: {
    data?: FiatRegionsResponse;
    isLoading: boolean;
    isError: boolean;
    error: { message: string } | null;
  };
}) {
  const t = text.fiatRails;
  const regions = query.data?.regions ?? [];
  return (
    <>
      <ReadState
        status={readStatus(query)}
        loadingText={text.common.loading}
        loadFailedText={t.loadFailed}
        errorMessage={query.error?.message}
      />
      {query.data && regions.length === 0 ? <EmptyState message={t.regions.empty} /> : null}
      {regions.map((region) => (
        <RegionRow key={region.region} region={region} />
      ))}
    </>
  );
}

/** One bordered ledger row with an optional action under it — the
 *  row shape the UPI accounts and invoices lists share. */
export function RowShell({
  label,
  right,
  children,
}: {
  label: string;
  right: string;
  children?: ReactNode;
}) {
  return (
    <div className="border-b border-line py-3 last:border-b-0">
      <LedgerRow label={label}>{right}</LedgerRow>
      {children}
    </div>
  );
}
