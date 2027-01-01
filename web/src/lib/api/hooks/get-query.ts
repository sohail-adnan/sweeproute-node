// Shared query factory (Gate 6 extraction for story C6). Split out
// of the per-area hook files: the bare read — one GET, one typed
// answer, no retry — is the shape the simple status hooks share,
// so it lives once here and the area files name only their route,
// their key and their type. Hooks that poll or transform the
// answer keep their own useQuery in their area file; story N4 adds
// the optional enabled flag for reads gated on an id or a pick.

import { useQuery, type QueryKey } from '@tanstack/react-query';
import { api } from '../client';

export function useQueryRequest<Res>(queryKey: QueryKey, queryFn: () => Promise<Res>, enabled = true) {
  return useQuery({
    queryKey,
    queryFn,
    retry: false,
    enabled,
  });
}

export function useGetQuery<Res>(queryKey: QueryKey, path: string, enabled = true) {
  return useQueryRequest(queryKey, () => api.get<Res>(path), enabled);
}
