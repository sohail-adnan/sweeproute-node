// Shared mutation factory (Gate 6 fix round for story C3). Split
// out of the per-area hook files: the bare POST mutation — one
// request body in, one typed answer out, no cache work — is the
// shape most write hooks share, so it lives once here and the area
// files name only their route and types. The invalidating variant
// of the same shape lives here too (useInvalidatingPost below).

import { useMutation, useQueryClient, type QueryKey } from '@tanstack/react-query';
import { api } from '../client';

export function usePostMutation<Req, Res>(path: string) {
  return useMutation({
    mutationFn: (body: Req) => api.post<Res>(path, body),
  });
}

// Invalidating POST factory (hook-file cleanup): the one shape
// the invalidating write hooks share — one request body in, one
// typed answer out, and on success every named query key is
// invalidated in the order named. Invoice creation (payments)
// is this shape; an area file names only its route, its types
// and its keys.
export function useInvalidatingPost<Req, Res>(path: string, invalidateKeys: readonly QueryKey[]) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: Req) => api.post<Res>(path, body),
    onSuccess: () => {
      for (const queryKey of invalidateKeys) {
        void queryClient.invalidateQueries({ queryKey });
      }
    },
  });
}

// Routed write factories (story N7): the call names its route
// (built by the calling area's path builders) and carries that
// route's body shape; on success every read under the named
// area prefix is invalidated, so lists and statuses re-read
// the state the node now holds. The Integrations console's
// useIntegrationPost is this same shape bound to its own
// prefix; these factories are the shared home for the areas
// that follow it. One factory serves both verbs — the verb is
// a call argument, never a second copy of the mutation.

function useRoutedWrite<Res, Req>(method: 'post' | 'put', invalidatePrefix: readonly string[]) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (call: { path: string; body?: Req }) =>
      method === 'post' ? api.post<Res>(call.path, call.body) : api.put<Res>(call.path, call.body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: [...invalidatePrefix] });
    },
  });
}

export function useRoutedPost<Res, Req = Record<string, unknown>>(invalidatePrefix: readonly string[]) {
  return useRoutedWrite<Res, Req>('post', invalidatePrefix);
}

export function useRoutedPut<Res, Req = Record<string, unknown>>(invalidatePrefix: readonly string[]) {
  return useRoutedWrite<Res, Req>('put', invalidatePrefix);
}

// Project action factory (MT-3 Gate 6 extraction): the per-project
// POST action — no body, the project id builds the route, and on
// success the reads the caller names for that project are
// invalidated in the order named. The Projects enable/disable
// actions and the Off-ramp connection approve/cancel actions are
// this one shape; each area file names only its route, its
// response type and its keys.
export function useProjectActionMutation<Res>(
  pathFor: (projectId: string) => string,
  invalidateKeys: (projectId: string) => readonly QueryKey[],
) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (projectId: string) => api.post<Res>(pathFor(projectId)),
    onSuccess: (_res, projectId) => {
      for (const queryKey of invalidateKeys(projectId)) {
        void queryClient.invalidateQueries({ queryKey });
      }
    },
  });
}
