// Shared mutation factory (Gate 6 fix round for story C3). Split
// out of the per-area hook files: the bare POST mutation — one
// request body in, one typed answer out, no cache work — is the
// shape most write hooks share, so it lives once here and the area
// files name only their route and types. Hooks that invalidate
// queries on success keep their own useMutation in their area file.

import { useMutation } from '@tanstack/react-query';
import { api } from '../client';

export function usePostMutation<Req, Res>(path: string) {
  return useMutation({
    mutationFn: (body: Req) => api.post<Res>(path, body),
  });
}
