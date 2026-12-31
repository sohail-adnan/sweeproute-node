// Shared query factory (Gate 6 extraction for story C6). Split out
// of the per-area hook files: the bare read — one GET, one typed
// answer, no retry — is the shape the simple status hooks share,
// so it lives once here and the area files name only their route,
// their key and their type. Hooks that poll, gate on input or
// transform the answer keep their own useQuery in their area file.

import { useQuery, type QueryKey } from '@tanstack/react-query';
import { api } from '../client';

export function useGetQuery<Res>(queryKey: QueryKey, path: string) {
  return useQuery({
    queryKey,
    queryFn: () => api.get<Res>(path),
    retry: false,
  });
}
