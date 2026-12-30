// Off-ramp conversion logic (migration packet F5), ported from the
// retired web/app.js off-ramp section (PRs 310/312/313): the seven
// job stages, the money-location and estimate/final note builders,
// and the one-signature transfer flow. Non-custodial: the merchant's
// browser wallet signs the transfer to the exchange deposit
// address; this code never holds keys. All wording comes from the
// central text module (text.offramp); this module holds only the
// stage order and the arithmetic the retired helpers ran.
import { fill, text } from '../config/text';
import type { OfframpJob, OfframpTransfer } from './api/types';
import type { EthereumProvider } from './escrow';
import { formatTokenUnits } from './utils';

/** The seven conversion stages, in order (the retired
 * OFFRAMP_STAGES key order; the labels live in text.offramp.stages). */
export const OFFRAMP_STAGE_KEYS = [
  'awaiting_transfer',
  'transfer_submitted',
  'credited',
  'sell_placed',
  'sold',
  'withdrawal_requested',
  'completed',
] as const;

export function offrampStageLabel(stage: string): string {
  return text.offramp.stages[stage] ?? stage;
}

/** A job the Conversions page keeps refreshing for: not stopped,
 * not completed, and not still waiting for its signed transfer
 * (the retired pageConversions() active test). */
export function isOfframpJobActive(job: OfframpJob): boolean {
  return !job.failedStage && job.stage !== 'completed' && job.stage !== 'awaiting_transfer';
}

/** Fiat minor units at two decimals — the retired fiatMinor():
 * "Unavailable" for a missing figure. */
export function fiatMinor(minor: number | null | undefined): string {
  if (minor === null || minor === undefined) return text.common.unavailable;
  return formatTokenUnits(String(minor), 2);
}

/** Where the money sits at a job's stage (the retired
 * offrampMoneyLocation()): the failed stage decides when the job
 * stopped. */
export function offrampMoneyLocation(job: OfframpJob): string {
  const t = text.offramp.locations;
  const stage = job.failedStage || job.stage;
  if (stage === 'awaiting_transfer') return t.wallet;
  if (stage === 'transfer_submitted' || stage === 'credited') return t.exchange;
  if (stage === 'sell_placed' || stage === 'sold') return t.exchange;
  if (stage === 'withdrawal_requested') return t.payout;
  return t.bank;
}

/** The estimate line under a running job (the retired
 * offrampEstimateNote()): a live quote when the job carries one,
 * the no-quote wording when it does not. */
export function offrampEstimateNote(job: OfframpJob): string {
  const t = text.offramp;
  if (job.estimateFiatMinor !== null && job.estimateFiatMinor !== undefined) {
    return fill(t.estimateNote, {
      currency: job.fiatCurrency,
      amount: fiatMinor(job.estimateFiatMinor),
    });
  }
  return t.estimateNone;
}

/** The final line under a completed job (the retired
 * offrampFinalNote()): the final figure, the difference from the
 * estimate split into market movement and exchange fees, and the
 * no-SweepRoute-fee statement. */
export function offrampFinalNote(job: OfframpJob): string {
  const t = text.offramp;
  const fees = (job.tradingFeeFiatMinor || 0) + (job.withdrawalFeeFiatMinor || 0);
  let move: string | null = null;
  if (
    job.estimateFiatMinor !== null &&
    job.estimateFiatMinor !== undefined &&
    job.grossFiatMinor !== null &&
    job.grossFiatMinor !== undefined &&
    job.estimateFeeMinor !== null &&
    job.estimateFeeMinor !== undefined
  ) {
    move = job.fiatCurrency + ' ' + fiatMinor(job.grossFiatMinor - job.estimateFeeMinor - job.estimateFiatMinor);
  }
  const hasEstimate = job.estimateFiatMinor !== null && job.estimateFiatMinor !== undefined;
  const diff = hasEstimate ? (job.finalFiatMinor ?? 0) - (job.estimateFiatMinor ?? 0) : null;
  return fill(t.finalNote, {
    currency: job.fiatCurrency,
    final: fiatMinor(job.finalFiatMinor),
    diff: diff === null ? t.noEstimate : job.fiatCurrency + ' ' + fiatMinor(diff),
    move: move === null ? t.moveUnknown : move,
    fees: job.fiatCurrency + ' ' + fiatMinor(fees),
    trading: job.fiatCurrency + ' ' + fiatMinor(job.tradingFeeFiatMinor),
    withdrawal: job.fiatCurrency + ' ' + fiatMinor(job.withdrawalFeeFiatMinor),
  });
}

export type SignTransferOutcome =
  | { kind: 'no-wallet' }
  | { kind: 'switch-chain' }
  | { kind: 'sent'; txHash: string };

export interface SignTransferDeps {
  ethereum?: EthereumProvider;
}

/**
 * The one signature of the conversion (the retired
 * signOfframpTransfer(), wallet half): ask the browser wallet for
 * its account, switch it to the wallet's chain, and send the
 * server-built transfer call from the contract wallet. A missing
 * wallet and a refused chain switch are outcomes, not errors —
 * the page words them; a refused or failed send throws, and the
 * page reports it as the retired page did. Recording the sent
 * hash with the node is the caller's step (the record-transfer
 * hook), so the page owns the message order.
 */
export async function signTransferWithWallet(
  transfer: OfframpTransfer,
  deps: SignTransferDeps,
): Promise<SignTransferOutcome> {
  const ethereum = deps.ethereum;
  if (!ethereum || typeof ethereum.request !== 'function') {
    return { kind: 'no-wallet' };
  }
  const accounts = (await ethereum.request({ method: 'eth_requestAccounts' })) as string[] | null;
  const from = accounts && accounts[0];
  if (!from) throw new Error('No wallet account selected');
  const chainHex = '0x' + Number(transfer.chainId).toString(16);
  try {
    await ethereum.request({
      method: 'wallet_switchEthereumChain',
      params: [{ chainId: chainHex }],
    });
  } catch {
    return { kind: 'switch-chain' };
  }
  const txHash = (await ethereum.request({
    method: 'eth_sendTransaction',
    params: [{ from, to: transfer.walletAddress, data: transfer.calldata, value: '0x0' }],
  })) as string;
  return { kind: 'sent', txHash };
}
