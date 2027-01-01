export type SearchKind = 'project' | 'payment' | 'delivery' | 'audit';

export interface SearchResult {
  docId: string;
  merchantDomain: string;
  kind: SearchKind;
  title: string;
  body: string;
  score: number;
}

export interface SearchResponse {
  results: SearchResult[];
}
