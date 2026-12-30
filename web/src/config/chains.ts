import { fill, text } from './text';
import type { ChainMetaEntry } from '../lib/escrow';

// THE chain table (migration packet F2): the retired web/app.js
// CHAIN_META and CHAIN_ORDER, carried over value-for-value — name,
// testnet flag, token decimals and symbol, public RPC and explorer,
// and the native-currency entry the escrow claim flow hands to the
// wallet when it must add a chain (lib/escrow.ts ChainMetaEntry).
// Chain facts are configuration (DESIGN rule 5): pages read them
// from here, never from literals of their own.

export interface ChainMeta extends ChainMetaEntry {
  testnet: boolean;
  /** Token decimals for the chain's dashboard token (USDC/USDT). */
  decimals: number;
  /** Token symbol for the chain's dashboard token. */
  symbol: string;
}

// The display names themselves stay single-sourced in the text
// module (text.chains.names); this table references them so a chain
// name exists in exactly one place.
export const CHAIN_META: Record<number, ChainMeta> = {
  8453: {
    name: text.chains.names[8453],
    testnet: false,
    decimals: 6,
    symbol: 'USDC',
    rpc: 'https://mainnet.base.org',
    explorer: 'https://basescan.org/tx/',
    currency: { name: 'ETH', symbol: 'ETH', decimals: 18 },
  },
  84532: {
    name: text.chains.names[84532],
    testnet: true,
    decimals: 6,
    symbol: 'USDC',
    rpc: 'https://sepolia.base.org',
    explorer: 'https://sepolia.basescan.org/tx/',
    currency: { name: 'ETH', symbol: 'ETH', decimals: 18 },
  },
  56: {
    name: text.chains.names[56],
    testnet: false,
    decimals: 18,
    symbol: 'USDT',
    rpc: 'https://bsc-dataseed.binance.org',
    explorer: 'https://bscscan.com/tx/',
    currency: { name: 'BNB', symbol: 'BNB', decimals: 18 },
  },
  97: {
    name: text.chains.names[97],
    testnet: true,
    decimals: 18,
    symbol: 'USDT',
    rpc: 'https://data-seed-prebsc-1-s1.binance.org:8545',
    explorer: 'https://testnet.bscscan.com/tx/',
    currency: { name: 'tBNB', symbol: 'tBNB', decimals: 18 },
  },
};

// Explicit order, testnets first: numeric object keys sort 56 first,
// which would silently default invoice and sweep forms to BSC mainnet
// (18 decimals) instead of a testnet. Never rely on key order for
// money forms. (The retired app.js carried the same warning.)
export const CHAIN_ORDER = [84532, 97, 8453, 56] as const;

// Allowlisted token contracts per chain, ported from the retired
// web/app.js ALLOWLISTED_CHAIN_TOKENS so the checkout page refuses to
// build an ERC-20 transfer for an unexpected token address.
export const ALLOWLISTED_CHAIN_TOKENS: Record<number, string> = {
  8453: '0x833589fcd6edb6e08f4c7c32d4f71b54bda02913',
  84532: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
  56: '0x55d398326f99059ff775485246999027b3197955',
};

/** The plain-English chain name, as the retired chainName() gave it. */
export function chainName(chainId: number | undefined): string {
  if (chainId === undefined) return text.common.unavailable;
  return CHAIN_META[chainId]?.name ?? fill(text.chains.fallback, { id: chainId });
}

/** The "{name} ({symbol})" label the retired chain selects used. */
export function chainOptionLabel(chainId: number): string {
  const meta = CHAIN_META[chainId];
  return meta ? meta.name + ' (' + meta.symbol + ')' : fill(text.chains.fallback, { id: chainId });
}
