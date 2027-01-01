import { useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { MutationButton } from '../components/ui/button';
import { FormField, Input } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { ReadState } from '../components/ui/read-state';
import { CHAIN_META, chainName } from '../config/chains';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { DetailPage } from '../layouts/detail-page';
import { useEscrow } from '../lib/api/hooks';
import type { EscrowApiRow } from '../lib/api/types';
import {
  claimGate,
  claimWithWallet,
  unavailableReason,
  waitReceipt,
  type EscrowRow,
  type EthereumProvider,
} from '../lib/escrow';
import { formatTokenUnits } from '../lib/utils';

// Escrow (packet F2): the retired pageEscrow() plus the rendering
// half of the retired web/escrow.js, composed on the typed claim
// module (lib/escrow.ts — ported line-by-line in F0; this page does
// not re-port or duplicate it). The warning banner, the row shape
// (chain · label, beneficiary, factory, escrowed amount), the
// destination box defaulted to the current wallet, the claim gate
// deciding the button, and the claim flow's status lines are the
// retired ones verbatim. The claim itself is signed by the OLD
// beneficiary wallet in the browser; this page never holds keys.
function amountText(row: EscrowApiRow): string {
  const t = text.money.escrow;
  if (row.pending === null || row.pending === undefined) {
    return fill(t.amountUnavailable, { reason: unavailableReason(row) });
  }
  return fill(t.amountDetail, {
    formatted: formatTokenUnits(row.pending, row.tokenDecimals),
    symbol: row.tokenSymbol,
    raw: row.pending,
  });
}

interface EscrowRowViewProps {
  row: EscrowApiRow;
  claiming: boolean;
  claimed: boolean;
  onClaim: (row: EscrowApiRow, destination: string) => void;
}

function EscrowRowView({ row, claiming, claimed, onClaim }: EscrowRowViewProps) {
  const t = text.money.escrow;
  const [destination, setDestination] = useState(row.beneficiary);
  // The retired row gated its button once, at render, on the
  // default destination (the current wallet); editing the box did
  // not re-gate it — the claim flow re-checks the gate with the
  // typed destination before anything is signed.
  const gate = useMemo(
    () =>
      claimGate({
        beneficiary: row.beneficiary,
        pending: row.pending,
        to: row.beneficiary,
        factory: row.factory,
        chainId: row.chainId,
        rpcConfigured: row.rpcConfigured,
        connected: null,
        connectedChainId: null,
      }),
    [row],
  );
  return (
    <div className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0">
      <div className="min-w-0">
        <div className="font-bold wrap-anywhere">
          {chainName(row.chainId)} · {row.label}
        </div>
        <div className="text-sm text-muted wrap-anywhere">
          {fill(t.beneficiary, { address: row.beneficiary })}
        </div>
        <div className="text-sm text-muted wrap-anywhere">{fill(t.factory, { address: row.factory })}</div>
        <div className="text-sm">{fill(t.escrowed, { amount: amountText(row) })}</div>
        <FormField label={t.destinationLabel}>
          <Input
            aria-label={t.destinationAria}
            value={destination}
            onChange={(e) => setDestination(e.target.value)}
          />
        </FormField>
      </div>
      <div className="flex-none">
        <MutationButton
          variant="primary"
          size="sm"
          disabled={!gate.ok}
          title={!gate.ok ? gate.reason : undefined}
          onClick={() => onClaim(row, destination)}
        mutation={{ isPending: claiming, isSuccess: claimed }}
        labels={t.claimAction}>
          {t.claim}
        </MutationButton>
      </div>
    </div>
  );
}

export function EscrowPage() {
  const navigate = useNavigate();
  const page = pageById('escrow');
  const t = text.money.escrow;
  const escrowQ = useEscrow();
  const [msg, setMsg] = useState('');
  const [claimingKey, setClaimingKey] = useState<string | null>(null);
  const [claimedKey, setClaimedKey] = useState<string | null>(null);

  const runClaim = async (row: EscrowApiRow, destination: string) => {
    const key = row.chainId + ':' + row.beneficiary;
    setClaimingKey(key);
    setMsg(t.connecting);
    try {
      const ethereum = (window as { ethereum?: EthereumProvider }).ethereum;
      const claimRow: EscrowRow = {
        beneficiary: row.beneficiary,
        factory: row.factory,
        chainId: row.chainId,
        pending: row.pending,
        rpcConfigured: row.rpcConfigured,
      };
      const { txHash } = await claimWithWallet(claimRow, destination.trim(), {
        ethereum,
        chainMeta: CHAIN_META,
      });
      setMsg(fill(t.claimSent, { txHash }));
      const receipt = ethereum ? await waitReceipt(ethereum, txHash) : null;
      if (!receipt) {
        setMsg(fill(t.claimPending, { txHash }));
      } else if (receipt.status === '0x1') {
        setClaimedKey(key);
        setMsg(fill(t.claimConfirmed, { txHash }));
        void escrowQ.refetch();
      } else {
        setMsg(fill(t.claimFailed, { txHash }));
      }
    } catch (err) {
      setMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setClaimingKey(null);
    }
  };

  const rows = escrowQ.data?.rows ?? [];

  return (
    <DetailPage
      title={page.title}
      sub={page.sub}
      backLabel={t.back}
      onBack={() => navigate(pageById('invoices').path)}
    >
      <div className="mb-4 rounded-xl border border-line bg-warn-bg p-4">
        <strong>{t.noticeLead}</strong>
        {t.noticeBody}
      </div>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        <p className="text-sm text-muted" role="status">
          {msg}
        </p>
        {escrowQ.isLoading ? (
          <ReadState status="loading" loadingText={t.loading} loadFailedText={t.unavailable} />
        ) : escrowQ.isError ? (
          <p>{fill(t.unavailable, { message: escrowQ.error.message })}</p>
        ) : rows.length === 0 ? (
          <p className="text-muted">{t.empty}</p>
        ) : (
          <div>
            {rows.map((row) => (
              <EscrowRowView
                key={row.chainId + ':' + row.beneficiary}
                row={row}
                claiming={claimingKey === row.chainId + ':' + row.beneficiary}
                claimed={claimedKey === row.chainId + ':' + row.beneficiary}
                onClaim={(r, dest) => void runClaim(r, dest)}
              />
            ))}
          </div>
        )}
      </Panel>
    </DetailPage>
  );
}
