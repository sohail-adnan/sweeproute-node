// Escrow claim logic (issue 122, clause C18), ported line-by-line
// from the retired web/escrow.js. Non-custodial: this code never holds
// keys. The OLD beneficiary wallet signs claimEscrow(to) through
// EIP-1193 and pays gas. Changing the dashboard wallet alone does NOT
// move escrow; a new wallet receives funds only if the old wallet
// claims to it.
// Hand-rolled ABI encoding is limited to two fixed single-address
// calls; exact calldata vectors are asserted in
// scripts/escrow_claim_probe.mjs and src/escrow.rs.
// Scope of this port: the pure logic (encoding, decoding, the claim
// gate, the wallet flow). The rendering half of escrow.js ports as
// the Escrow page component in migration packet F2, which also
// restores the probe's row-rendering assertions as component tests.

export const CLAIM_SELECTOR = '0xf9b0631e'; // claimEscrow(address)
export const PENDING_SELECTOR = '0x6d5ddf71'; // pendingEscrow(address)
const ZERO = '0x0000000000000000000000000000000000000000';
export const WARNING =
  'Escrow is tied to the OLD beneficiary wallet. Only that old wallet can sign the claim. ' +
  'Changing the dashboard wallet alone does NOT move escrow. A new wallet receives the funds ' +
  'only if the old wallet claims to it.';

export interface EscrowRow {
  beneficiary: string;
  factory: string;
  chainId: number;
  /** Escrowed balance in smallest units, as a decimal string; null when the read is unavailable. */
  pending: string | null;
  rpcConfigured?: boolean;
}

export interface ClaimGateInput {
  beneficiary: string;
  pending: string | number | bigint | null | undefined;
  to: string;
  factory?: string;
  connected?: string | null;
  connectedChainId?: number | null;
  chainId: number;
  rpcConfigured?: boolean;
}

export interface ClaimGateResult {
  ok: boolean;
  reason: string;
}

export interface EthereumProvider {
  request: (args: { method: string; params?: unknown }) => Promise<unknown>;
}

export interface ChainMetaEntry {
  name: string;
  rpc: string;
  currency: { name: string; symbol: string; decimals: number };
  explorer: string;
}

export interface ClaimDeps {
  ethereum?: EthereumProvider;
  chainMeta?: Record<number, ChainMetaEntry>;
  sleep?: (ms: number) => Promise<void>;
}

export interface ReceiptLike {
  status?: string;
}

export function isAddress(a: unknown): boolean {
  return /^0x[0-9a-fA-F]{40}$/.test(String(a ?? '').trim());
}

export function sameAddress(a: unknown, b: unknown): boolean {
  return (
    isAddress(a) &&
    isAddress(b) &&
    String(a).trim().toLowerCase() === String(b).trim().toLowerCase()
  );
}

function encodeAddressCall(selector: string, addr: string): string {
  if (!isAddress(addr)) throw new Error('invalid address: ' + addr);
  return selector + String(addr).trim().slice(2).toLowerCase().padStart(64, '0');
}

export function encodeClaimEscrow(to: string): string {
  return encodeAddressCall(CLAIM_SELECTOR, to);
}

export function encodePendingEscrow(beneficiary: string): string {
  return encodeAddressCall(PENDING_SELECTOR, beneficiary);
}

export function decodeUint256(hex: unknown): string {
  const clean = String(hex ?? '')
    .trim()
    .replace(/^0x/i, '');
  if (!clean || clean.length > 64 || !/^[0-9a-fA-F]+$/.test(clean)) {
    throw new Error('invalid uint256 return data');
  }
  return BigInt('0x' + clean).toString(10);
}

export function unavailableReason(row: { rpcConfigured?: boolean }): string {
  return row.rpcConfigured
    ? 'configured RPC read failed or reported the wrong chain'
    : 'no RPC configured';
}

/* Pure claim gate, asserted by the probe. */
export function claimGate(g: ClaimGateInput): ClaimGateResult {
  if (!g || !isAddress(g.beneficiary)) return { ok: false, reason: 'invalid beneficiary' };
  if (g.pending === null || g.pending === undefined) {
    return { ok: false, reason: 'escrow balance unavailable (' + unavailableReason(g) + ')' };
  }
  let pending: bigint;
  try {
    pending = BigInt(String(g.pending));
  } catch {
    return { ok: false, reason: 'invalid escrow balance' };
  }
  if (pending <= 0n) return { ok: false, reason: 'no escrowed funds' };
  if (!isAddress(g.to)) return { ok: false, reason: 'destination is not a valid address' };
  if (sameAddress(g.to, ZERO)) return { ok: false, reason: 'destination cannot be the zero address' };
  if (isAddress(g.factory) && sameAddress(g.to, g.factory)) {
    return { ok: false, reason: 'destination cannot be the factory' };
  }
  if (g.connected && !sameAddress(g.connected, g.beneficiary)) {
    return {
      ok: false,
      reason: 'connected wallet is not the old beneficiary wallet; only the old wallet can claim',
    };
  }
  if (
    g.connectedChainId !== null &&
    g.connectedChainId !== undefined &&
    Number(g.connectedChainId) !== Number(g.chainId)
  ) {
    return { ok: false, reason: 'wrong chain: switch to chain ' + g.chainId };
  }
  return { ok: true, reason: '' };
}

export async function claimWithWallet(
  row: EscrowRow,
  to: string,
  deps: ClaimDeps,
): Promise<{ txHash: string; from: string }> {
  const eth = deps.ethereum;
  if (!eth || typeof eth.request !== 'function') {
    throw new Error('No browser wallet detected. Open this dashboard in a wallet browser to claim.');
  }
  const accounts = (await eth.request({ method: 'eth_requestAccounts' })) as string[] | undefined;
  const from = accounts && accounts[0];
  if (!from) throw new Error('No wallet account selected');
  let gate = claimGate({ ...row, to, connected: from, connectedChainId: null });
  if (!gate.ok) throw new Error(gate.reason);
  const chainHex = '0x' + Number(row.chainId).toString(16);
  try {
    await eth.request({ method: 'wallet_switchEthereumChain', params: [{ chainId: chainHex }] });
  } catch (swErr) {
    const meta = deps.chainMeta && deps.chainMeta[Number(row.chainId)];
    const code = (swErr as { code?: number } | null)?.code;
    if (code === 4902 && meta) {
      await eth.request({
        method: 'wallet_addEthereumChain',
        params: [
          {
            chainId: chainHex,
            chainName: meta.name,
            rpcUrls: [meta.rpc],
            nativeCurrency: meta.currency,
            blockExplorerUrls: [String(meta.explorer).replace(/tx\/$/, '')],
          },
        ],
      });
    } else {
      throw swErr;
    }
  }
  const currentChain = parseInt(
    (await eth.request({ method: 'eth_chainId' })) as string,
    16,
  );
  gate = claimGate({ ...row, to, connected: from, connectedChainId: currentChain });
  if (!gate.ok) throw new Error(gate.reason);
  // Fresh balance + simulation: a still-blacklisted destination reverts
  // here, before gas is spent, and funds stay in escrow.
  const fresh = decodeUint256(
    await eth.request({
      method: 'eth_call',
      params: [{ to: row.factory, data: encodePendingEscrow(row.beneficiary) }, 'latest'],
    }),
  );
  gate = claimGate({ ...row, pending: fresh, to, connected: from, connectedChainId: currentChain });
  if (!gate.ok) throw new Error(gate.reason);
  try {
    await eth.request({
      method: 'eth_call',
      params: [{ from, to: row.factory, data: encodeClaimEscrow(to) }, 'latest'],
    });
  } catch (simErr) {
    throw new Error(
      'Claim would fail (destination may still be blacklisted). Funds stay in escrow; ' +
        'try a clean destination address. ' +
        (simErr instanceof Error ? simErr.message : String(simErr)),
    );
  }
  const txHash = (await eth.request({
    method: 'eth_sendTransaction',
    params: [{ from, to: row.factory, data: encodeClaimEscrow(to), value: '0x0' }],
  })) as string;
  return { txHash, from };
}

export async function waitReceipt(
  ethereum: EthereumProvider,
  txHash: string,
  deps?: ClaimDeps,
): Promise<ReceiptLike | null> {
  const sleep =
    (deps && deps.sleep) || ((ms: number) => new Promise<void>((r) => setTimeout(r, ms)));
  for (let i = 0; i < 60; i++) {
    const receipt = (await ethereum.request({
      method: 'eth_getTransactionReceipt',
      params: [txHash],
    })) as ReceiptLike | null;
    if (receipt) return receipt;
    await sleep(3000);
  }
  return null; // still pending; caller says so, never claims success
}
