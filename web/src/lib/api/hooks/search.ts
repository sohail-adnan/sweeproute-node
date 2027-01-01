// Shared node merchant-data search. Results are only presentation
// hints: pages use the IDs to filter their existing authorized reads.
import { useQuery } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { SearchResponse } from '../types';

export function useSearch(query: string, scope?: string, enabled = true) {
  const normalizedQuery = query.trim();
  return useQuery({
    queryKey: queryKeys.search(normalizedQuery, scope),
    queryFn: () => {
      const params = new URLSearchParams({ q: normalizedQuery });
      if (scope) params.set('scope', scope);
      return api.get<SearchResponse>(`/api/search?${params.toString()}`);
    },
    enabled: enabled && normalizedQuery.length > 0,
  });
}
