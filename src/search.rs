//! Embedded search (Tantivy), feature `search`, off by default.
//!
//! Library: tantivy `0.25` (MIT). Tantivy owns tokenising, indexing,
//! BM25 ranking and query parsing; this file is only domain glue:
//! the schema, the merchant-domain filter, and hit mapping.
//!
//! Scope, stated plainly:
//! - Documents are operator/merchant records only: an id, a kind, a
//!   title and a body. There is deliberately no field for a secret,
//!   password, token or key, so secret-like values cannot be indexed
//!   through this module at all (proven by the schema test below).
//! - Every search is filtered by the exact `merchant_domain` term as
//!   a mandatory clause, so a search scoped to one merchant can never
//!   return another merchant's documents (proven below).
//! - The index lives in RAM and is rebuildable from scratch: the
//!   caller keeps the source documents, [`MerchantSearch::rebuild`]
//!   deletes the whole index and builds a fresh one from them, and
//!   nothing here is the source of truth.

use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, Occur, Query, QueryParser, TermQuery};
use tantivy::schema::{Field, IndexRecordOption, Schema, Value, STORED, STRING, TEXT};
use tantivy::{doc, Index, TantivyDocument, TantivyError, Term};

/// One searchable operator/merchant document. No secret-like field
/// exists on this struct by design; see the module docs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchDocument {
    pub doc_id: String,
    /// Merchant domain (tenant key). Search is always scoped to
    /// exactly one domain; see [`MerchantSearch::search`].
    pub merchant_domain: String,
    /// Document kind, for example `operator` or `merchant`.
    pub kind: String,
    pub title: String,
    pub body: String,
}

/// One search result, already scoped to the searched merchant domain.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub doc_id: String,
    pub merchant_domain: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub score: f32,
}

struct Fields {
    doc_id: Field,
    merchant_domain: Field,
    kind: Field,
    title: Field,
    body: Field,
}

fn build_schema() -> (Schema, Fields) {
    let mut builder = Schema::builder();
    let fields = Fields {
        doc_id: builder.add_text_field("doc_id", STRING | STORED),
        merchant_domain: builder.add_text_field("merchant_domain", STRING | STORED),
        kind: builder.add_text_field("kind", STRING | STORED),
        title: builder.add_text_field("title", TEXT | STORED),
        body: builder.add_text_field("body", TEXT | STORED),
    };
    (builder.build(), fields)
}

/// Field names in the search schema, in declaration order. Tests use
/// this to prove no secret-like field is indexed.
#[must_use]
#[cfg(test)]
pub fn schema_field_names() -> Vec<String> {
    let (schema, _) = build_schema();
    schema
        .fields()
        .map(|(_, entry)| entry.name().to_string())
        .collect()
}

/// A Tantivy index scoped by merchant domain.
pub struct MerchantSearch {
    index: Index,
    fields: Fields,
}

impl MerchantSearch {
    /// An empty index.
    pub fn new_empty() -> Result<Self, TantivyError> {
        let (schema, fields) = build_schema();
        Ok(Self {
            index: Index::builder().schema(schema).create_in_ram()?,
            fields,
        })
    }

    /// Build a fresh index from `docs` (the rebuild-from-scratch
    /// entry point).
    pub fn build(docs: &[SearchDocument]) -> Result<Self, TantivyError> {
        let search = Self::new_empty()?;
        search.add_documents(docs)?;
        Ok(search)
    }

    /// Delete the whole index and rebuild it from `docs`. Documents
    /// that are not in `docs` are gone afterwards; there is no merge
    /// with the old index. Test-only for now: production callers build
    /// a fresh index with [`MerchantSearch::build`] per search.
    #[cfg(test)]
    pub fn rebuild(&mut self, docs: &[SearchDocument]) -> Result<(), TantivyError> {
        *self = Self::build(docs)?;
        Ok(())
    }

    /// Add documents to the index and commit them.
    pub fn add_documents(&self, docs: &[SearchDocument]) -> Result<(), TantivyError> {
        let mut writer = self.index.writer(50_000_000)?;
        for input in docs {
            writer.add_document(doc!(
                self.fields.doc_id => input.doc_id.as_str(),
                self.fields.merchant_domain => input.merchant_domain.as_str(),
                self.fields.kind => input.kind.as_str(),
                self.fields.title => input.title.as_str(),
                self.fields.body => input.body.as_str(),
            ))?;
        }
        writer.commit()?;
        Ok(())
    }

    /// Search `title`/`body` for `query_text`, restricted to exactly
    /// `merchant_domain`. The domain term is a mandatory clause of
    /// the boolean query, not a post-filter, so other merchants'
    /// documents cannot appear in the results.
    pub fn search(
        &self,
        merchant_domain: &str,
        query_text: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, TantivyError> {
        if merchant_domain.is_empty() || query_text.trim().is_empty() || limit == 0 {
            return Err(TantivyError::InvalidArgument(
                "merchant domain, query and a positive limit are required".to_string(),
            ));
        }
        let parser = QueryParser::for_index(&self.index, vec![self.fields.title, self.fields.body]);
        let text_query = parser.parse_query(query_text)?;
        let domain_term = Term::from_field_text(self.fields.merchant_domain, merchant_domain);
        let domain_query = TermQuery::new(domain_term, IndexRecordOption::Basic);
        let scoped: BooleanQuery = BooleanQuery::new(vec![
            (Occur::Must, Box::new(domain_query) as Box<dyn Query>),
            (Occur::Must, text_query),
        ]);
        let reader = self.index.reader()?;
        let searcher = reader.searcher();
        let top = searcher.search(&scoped, &TopDocs::with_limit(limit))?;
        let mut hits = Vec::with_capacity(top.len());
        for (score, address) in top {
            let retrieved: TantivyDocument = searcher.doc(address)?;
            let text = |field: Field| {
                retrieved
                    .get_first(field)
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string()
            };
            hits.push(SearchHit {
                doc_id: text(self.fields.doc_id),
                merchant_domain: text(self.fields.merchant_domain),
                kind: text(self.fields.kind),
                title: text(self.fields.title),
                body: text(self.fields.body),
                score,
            });
        }
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::{schema_field_names, MerchantSearch, SearchDocument};

    fn doc(id: &str, domain: &str, kind: &str, title: &str, body: &str) -> SearchDocument {
        SearchDocument {
            doc_id: id.to_string(),
            merchant_domain: domain.to_string(),
            kind: kind.to_string(),
            title: title.to_string(),
            body: body.to_string(),
        }
    }

    fn fixture() -> Vec<SearchDocument> {
        vec![
            doc(
                "a-invoice",
                "merchant-a.example",
                "merchant",
                "Invoice guide",
                "How a merchant reads an invoice and the sweep fee.",
            ),
            doc(
                "b-invoice",
                "merchant-b.example",
                "merchant",
                "Invoice guide",
                "How a merchant reads an invoice and the sweep fee.",
            ),
            doc(
                "ops-runbook",
                "merchant-a.example",
                "operator",
                "Operator runbook",
                "Operator steps for a stuck invoice payout.",
            ),
        ]
    }

    #[test]
    fn search_for_merchant_a_never_returns_merchant_b() {
        let search = MerchantSearch::build(&fixture()).expect("build index");
        // Both merchants have an identical "invoice" document; the
        // scoped search must return only merchant A's copy.
        let hits_a = search
            .search("merchant-a.example", "invoice", 10)
            .expect("search a");
        assert!(!hits_a.is_empty(), "merchant A must find its invoice doc");
        assert!(
            hits_a
                .iter()
                .all(|hit| hit.merchant_domain == "merchant-a.example"),
            "merchant A search leaked another domain: {hits_a:?}"
        );
        assert!(hits_a.iter().any(|hit| hit.doc_id == "a-invoice"));
        assert!(!hits_a.iter().any(|hit| hit.doc_id == "b-invoice"));

        let hits_b = search
            .search("merchant-b.example", "invoice", 10)
            .expect("search b");
        assert_eq!(hits_b.len(), 1, "merchant B sees exactly its own doc");
        assert_eq!(hits_b[0].doc_id, "b-invoice");

        let hits_none = search
            .search("merchant-c.example", "invoice", 10)
            .expect("search unknown domain");
        assert!(hits_none.is_empty(), "unknown domain must find nothing");
    }

    #[test]
    fn secret_like_fields_are_not_indexed() {
        let names = schema_field_names();
        assert_eq!(
            names,
            ["doc_id", "merchant_domain", "kind", "title", "body"],
            "schema is exactly the non-secret document fields"
        );
        for name in &names {
            for banned in ["secret", "password", "token", "key", "credential"] {
                assert!(
                    !name.contains(banned),
                    "schema field {name} must not be secret-like ({banned})"
                );
            }
        }
    }

    #[test]
    fn rebuild_deletes_old_documents_and_rebuilds_from_scratch() {
        let mut search = MerchantSearch::build(&fixture()).expect("build index");
        assert_eq!(
            search
                .search("merchant-a.example", "invoice", 10)
                .expect("search before rebuild")
                .len(),
            2
        );
        // Rebuild with a disjoint set: every old document must be
        // gone, and the new set must be searchable.
        let replacement = vec![doc(
            "a-refund",
            "merchant-a.example",
            "merchant",
            "Refund guide",
            "How a merchant issues a refund.",
        )];
        search.rebuild(&replacement).expect("rebuild");
        assert!(
            search
                .search("merchant-a.example", "invoice", 10)
                .expect("search old term after rebuild")
                .is_empty(),
            "rebuild must delete the old index, not merge it"
        );
        let hits = search
            .search("merchant-a.example", "refund", 10)
            .expect("search new term after rebuild");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].doc_id, "a-refund");
        // Rebuilding from an empty set is a complete delete.
        search.rebuild(&[]).expect("rebuild empty");
        assert_eq!(
            search
                .search("merchant-a.example", "refund", 10)
                .expect("search after empty rebuild")
                .len(),
            0
        );
    }

    #[test]
    fn add_documents_then_search_finds_them_in_their_domain_only() {
        let search = MerchantSearch::new_empty().expect("empty index");
        assert_eq!(
            search
                .search("merchant-a.example", "webhook", 10)
                .expect("search empty index")
                .len(),
            0
        );
        search
            .add_documents(&[doc(
                "a-webhook",
                "merchant-a.example",
                "merchant",
                "Webhook retries",
                "A failed webhook is retried with backoff.",
            )])
            .expect("add document");
        let hits = search
            .search("merchant-a.example", "webhook", 10)
            .expect("search after add");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].doc_id, "a-webhook");
        assert_eq!(hits[0].kind, "merchant");
    }

    #[test]
    fn search_rejects_empty_domain_query_and_limit() {
        let search = MerchantSearch::build(&fixture()).expect("build index");
        assert!(search.search("", "invoice", 10).is_err());
        assert!(search.search("merchant-a.example", "  ", 10).is_err());
        assert!(search.search("merchant-a.example", "invoice", 0).is_err());
    }
}
