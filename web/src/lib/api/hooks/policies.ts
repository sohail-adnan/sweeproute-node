import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { FeePolicyResponse, UpsertFeePolicyRequest, UpsertFeePolicyResponse } from '../types';

export function useFeePolicy(chainId: string, operatorCollector: string) {
  return useQuery({
    queryKey: queryKeys.feePolicy(chainId, operatorCollector),
    queryFn: () => {
      const params = new URLSearchParams({ chainId, operatorCollector });
      return api.get<FeePolicyResponse>('/admin/policies?' + params.toString());
    },
    enabled: chainId.length > 0 && operatorCollector.length > 0,
    retry: false,
  });
}

export function useUpsertFeePolicy() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: UpsertFeePolicyRequest) =>
      api.put<UpsertFeePolicyResponse>('/admin/policies', body),
    onSuccess: (_response, body) => {
      void queryClient.invalidateQueries({
        queryKey: queryKeys.feePolicy(String(body.policy.chainId), body.policy.operatorCollector),
      });
    },
  });
}
