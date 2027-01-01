import { useState } from 'react';
import { hasNavPermission, type NavPermission } from '../../../config/nav';
import { edition } from '../../../editions';
import { useRbacMe } from './rbac';
import { useSearch } from './search';
import { usePayments } from './payments';
import { useProjects } from './projects';
import type { SearchKind, SearchResult } from '../types';

export interface MerchantSearchState {
  query: string;
  setQuery: (value: string) => void;
  canSearch: boolean;
  hasQuery: boolean;
  results: SearchResult[];
  isLoading: boolean;
  isError: boolean;
}

export function useMerchantSearch(permission?: NavPermission, scope?: string): MerchantSearchState {
  const [query, setQuery] = useState('');
  const meQ = useRbacMe();
  const canSearch =
    edition.name === 'node' &&
    Boolean(permission) &&
    meQ.isSuccess &&
    hasNavPermission(meQ.data.permissions, permission);
  const searchQ = useSearch(query, scope, canSearch);

  return {
    query,
    setQuery,
    canSearch,
    hasQuery: query.trim().length > 0,
    results: searchQ.data?.results ?? [],
    isLoading: searchQ.isFetching,
    isError: searchQ.isError,
  };
}

export function usePaymentSearch(permission?: NavPermission) {
  const paymentsQ = usePayments();
  const projectsQ = useProjects();
  const search = useMerchantSearch(permission);
  const isLoading = paymentsQ.isLoading || projectsQ.isLoading;
  const isError = paymentsQ.isError || projectsQ.isError;
  const refetch = () => {
    void paymentsQ.refetch();
    void projectsQ.refetch();
  };
  return { paymentsQ, projectsQ, search, isLoading, isError, refetch };
}

export function filterBySearch<T extends { id: string }>(
  rows: T[],
  search: MerchantSearchState,
  kind: SearchKind,
): T[] {
  if (!search.hasQuery || !search.canSearch || search.isLoading || search.isError) return rows;
  const ids = new Set(search.results.filter((result) => result.kind === kind).map((result) => result.docId));
  return rows.filter((row) => ids.has(row.id));
}


export function usePaymentListSearch(permission?: NavPermission) {
  const paymentSearch = usePaymentSearch(permission);
  const payments = paymentSearch.paymentsQ.data?.payments ?? [];
  const projects = paymentSearch.projectsQ.data?.projects ?? [];
  const projectName = (id?: string) => projects.find((project) => project.id === id)?.name;
  return { ...paymentSearch, payments, projects, projectName };
}
