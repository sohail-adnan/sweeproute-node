import { useGetQuery } from './get-query';
import { useRoutedPut } from './post-mutation';
import { queryKeys } from './query-keys';
import type { DeploymentsResponse, UpsertDeploymentRequest, UpsertDeploymentResponse } from '../types';

export function useDeployments() {
  return useGetQuery<DeploymentsResponse>(queryKeys.deployments, '/admin/deployments');
}

export function useUpsertDeployment() {
  return useRoutedPut<UpsertDeploymentResponse, UpsertDeploymentRequest>(queryKeys.deployments);
}
