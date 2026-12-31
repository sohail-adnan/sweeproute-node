// settings hooks (story N9). Split out of lib/api/hooks.ts
// (packet REG-SPLIT): one file per screen area; pages import
// hooks from the lib/api/hooks barrel, never from this file
// directly. The configuration surface is the only path the
// settings screen uses to read or change a configuration value:
// reads and writes both travel the central config API.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type {
  ConfigSurfaceEntry,
  ConfigSurfaceResponse,
  UpdateConfigValueRequest,
} from '../types';

function fetchConfigSurface(): Promise<ConfigSurfaceResponse> {
  return api.get<ConfigSurfaceResponse>('/api/settings/config');
}

function putConfigValue(request: UpdateConfigValueRequest): Promise<ConfigSurfaceEntry> {
  const path = `/api/settings/config/${encodeURIComponent(request.key)}`;
  return api.put<ConfigSurfaceEntry>(path, { value: request.value });
}

export function useConfigSurface() {
  return useQuery({ queryKey: queryKeys.configSurface, queryFn: fetchConfigSurface });
}
export function useUpdateConfigValue() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: putConfigValue,
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['settings'] });
    },
  });
}
