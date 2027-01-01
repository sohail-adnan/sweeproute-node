// Risk and operations hooks (story N8). Split out of
// lib/api/hooks.ts (packet REG-SPLIT): one file per screen
// area; pages import hooks from the lib/api/hooks barrel,
// never from this file directly.
//
// The routes of the Risk and operations screen: the blacklist
// monitor (src/api/blacklist.rs — Casbin-gated in the tenant
// domain on the blacklist resource, read for the status and
// update for pause and resume), the analytics funnel
// (src/api/health_routes.rs — the caller's tenant only), the
// live events socket (src/api/websocket.rs — the same session
// check as every operator route, before the upgrade), the
// operator off-ramp views (src/api/offramp.rs — the tenant
// jobs list is read-only oversight, the single-job read is
// project-gated, and the operator approve-change is the
// tenant-gated second approval of a pending connection
// change), the platform-collector Safe proposal
// (src/api/health_routes.rs — Casbin collector read) and the
// unified checkout creation (src/api/unified_checkout.rs —
// Casbin project gate). The screen adds no permission check
// of its own: the node enforces every gate, and the screen
// renders the served answer or the served refusal.

import { useEffect, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { useGetQuery } from './get-query';
import { queryKeys } from './query-keys';
import type {
  AnalyticsFunnelResponse,
  BlacklistActionRequest,
  BlacklistActionResponse,
  BlacklistStatusResponse,
  CreatedUnifiedCheckout,
  CreateUnifiedCheckoutRequest,
  OfframpConnectionResponse,
  OfframpJobResponse,
  OfframpJobsResponse,
  SafeProposalRequest,
  SafeProposalResponse,
  WsEvent,
} from '../types';

// ── Paths ───────────────────────────────────────────────────

export const blacklistStatusPath = '/api/blacklist/status';
export const blacklistPausePath = '/api/blacklist/pause';
export const blacklistResumePath = '/api/blacklist/resume';
export const operatorOfframpJobsPath = '/api/offramp/jobs';
export const safeProposalPath = '/api/platform-collector/safe-proposal';
export const eventsWsPath = '/api/events/ws';

export function analyticsFunnelPath(days: number): string {
  return `/api/analytics/funnel?days=${days}`;
}

export function operatorApproveChangePath(connectionId: string): string {
  return `/api/offramp/connections/${encodeURIComponent(connectionId)}/approve-change`;
}

export function projectOfframpJobPath(projectId: string, jobId: string): string {
  return `/api/projects/${encodeURIComponent(projectId)}/offramp/jobs/${encodeURIComponent(jobId)}`;
}

export function projectUnifiedCheckoutPath(projectId: string): string {
  return `/api/projects/${encodeURIComponent(projectId)}/checkout/unified`;
}

// ── Blacklist monitor ───────────────────────────────────────

export function useBlacklistStatus(enabled = true) {
  return useGetQuery<BlacklistStatusResponse>(queryKeys.blacklistStatus, blacklistStatusPath, enabled);
}

function useBlacklistAction(path: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: BlacklistActionRequest) => api.post<BlacklistActionResponse>(path, body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.blacklistStatus });
    },
  });
}

export function usePauseBlacklist() {
  return useBlacklistAction(blacklistPausePath);
}

export function useResumeBlacklist() {
  return useBlacklistAction(blacklistResumePath);
}

// ── Analytics funnel and live events ────────────────────────

export function useAnalyticsFunnel(days: number) {
  return useGetQuery<AnalyticsFunnelResponse>(queryKeys.analyticsFunnel(days), analyticsFunnelPath(days));
}

export type LiveEventsState = {
  status: 'connecting' | 'open' | 'closed';
  events: string[];
};

/** The live events feed: opens the events socket the way the
 * node serves it — same-origin, session checked by the node
 * before the upgrade — sends one ping so the node's heartbeat
 * proves the connection in both directions, and keeps the
 * newest served messages, newest first. The browser's own
 * WebSocket is the library here; the hook is only the state
 * glue (connect, collect, close on unmount). A socket the
 * node refuses or closes simply reads as closed. */
export function useLiveEvents(): LiveEventsState {
  const [state, setState] = useState<LiveEventsState>({ status: 'connecting', events: [] });
  useEffect(() => {
    if (typeof WebSocket === 'undefined' || typeof window === 'undefined') {
      setState({ status: 'closed', events: [] });
      return;
    }
    const scheme = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    let socket: WebSocket;
    try {
      socket = new WebSocket(`${scheme}//${window.location.host}${eventsWsPath}`);
    } catch {
      setState({ status: 'closed', events: [] });
      return;
    }
    socket.onopen = () => {
      setState((prev) => ({ ...prev, status: 'open' }));
      const ping: WsEvent = { type: 'ping', at_unix: Math.floor(Date.now() / 1000) };
      socket.send(JSON.stringify(ping));
    };
    socket.onmessage = (message: MessageEvent) => {
      const raw = typeof message.data === 'string' ? message.data : '';
      if (!raw) return;
      setState((prev) => ({ ...prev, events: [raw, ...prev.events].slice(0, 20) }));
    };
    socket.onclose = () => setState((prev) => ({ ...prev, status: 'closed' }));
    socket.onerror = () => setState((prev) => ({ ...prev, status: 'closed' }));
    return () => socket.close();
  }, []);
  return state;
}

// ── Off-ramp operator views ─────────────────────────────────

export function useOperatorOfframpJobs(enabled = true) {
  return useGetQuery<OfframpJobsResponse>(queryKeys.operatorOfframpJobs, operatorOfframpJobsPath, enabled);
}

export function useOfframpJob(projectId: string, jobId: string) {
  return useQuery({
    queryKey: queryKeys.offrampJob(projectId, jobId),
    queryFn: () => api.get<OfframpJobResponse>(projectOfframpJobPath(projectId, jobId)),
    enabled: Boolean(projectId && jobId),
    retry: false,
  });
}

export function useOperatorApproveOfframpChange() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (connectionId: string) =>
      api.post<OfframpConnectionResponse>(operatorApproveChangePath(connectionId)),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.operatorOfframpJobs });
    },
  });
}

// ── Platform collector Safe proposal ────────────────────────

export function useSafeProposal() {
  return useMutation({
    mutationFn: (body: SafeProposalRequest) => api.post<SafeProposalResponse>(safeProposalPath, body),
  });
}

// ── Unified checkout creation ───────────────────────────────

export function useCreateUnifiedCheckout() {
  return useMutation({
    mutationFn: (vars: { projectId: string; body: CreateUnifiedCheckoutRequest }) =>
      api.post<CreatedUnifiedCheckout>(projectUnifiedCheckoutPath(vars.projectId), vars.body),
  });
}
