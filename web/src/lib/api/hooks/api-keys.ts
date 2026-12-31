// api-keys hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation } from '@tanstack/react-query';
import { api } from '../client';
import type { RotateApiKeyResponse } from '../types';

export function useRotateApiKey() {
  return useMutation({
    mutationFn: (projectId: string) =>
      api.post<RotateApiKeyResponse>(
        '/api/projects/' + encodeURIComponent(projectId) + '/api-key/rotate',
      ),
  });
}
