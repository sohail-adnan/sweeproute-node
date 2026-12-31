// webhooks hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { DeliveriesResponse, UpdateWebhookRequest, UpdateWebhookResponse } from '../types';

export function useUpdateWebhook() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { projectId: string; body: UpdateWebhookRequest }) =>
      api.put<UpdateWebhookResponse>(
        '/api/projects/' + encodeURIComponent(vars.projectId) + '/webhook',
        vars.body,
      ),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.projects });
      void queryClient.invalidateQueries({ queryKey: queryKeys.overview });
    },
  });
}
export function useDeliveries() {
  return useQuery({
    queryKey: queryKeys.deliveries,
    queryFn: () => api.get<DeliveriesResponse>('/api/webhooks/deliveries'),
  });
}
export function useRetryDelivery() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (deliveryId: string) =>
      api.post('/api/webhooks/deliveries/' + encodeURIComponent(deliveryId) + '/retry'),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.deliveries });
    },
  });
}
