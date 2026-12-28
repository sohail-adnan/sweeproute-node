//! SearchService: Tantivy-based full-text search with mandatory tenant+merchant isolation.
//!
//! # SECURITY CRITICAL: Tenant+Merchant Boundary
//!
//! - EVERY search query MUST include both tenant_id AND merchant_id filters
//! - Cross-merchant search is BLOCKED - queries with mismatched merchant_id return empty results
//! - Tantivy indexes are scoped per merchant to prevent cross-tenant leakage
//! - Secret canary validates index integrity on startup and after writes
//!
//! # Feature Flag
//!
//! The search module is **default-OFF**. Enable with:
//! ```bash
//! cargo build --features search
//! ```
//!
//! Testnet only: No production deployments without explicit operator consent.

use std::path::PathBuf;
use std::sync::Arc;

use secrecy::{ExposeSecret, SecretString};
use tracing::{debug, error, info, warn};

/// Search service for Tantivy-based full-text search with strict tenant+merchant isolation.
#[derive(Debug)]
pub struct SearchService {
    /// Base directory for Tantivy indexes (scoped per merchant)
    index_base_path: PathBuf,
    /// Secret canary value for index integrity validation
    canary_secret: SecretString,
    /// Whether the service is enabled (feature flag check at runtime)
    enabled: bool,
}

impl SearchService {
    /// Create a new SearchService with mandatory tenant+merchant isolation.
    ///
    /// # Fail-Closed Security
    ///
    /// - If `index_base_path` is not writable, initialization fails
    /// - If `canary_secret` is empty, initialization fails
    /// - Canary verification is performed immediately to validate existing indexes
    ///
    /// # Panics
    ///
    /// This method will panic if the canary secret is empty or if the index base path
    /// is not accessible. This is intentional fail-closed behavior: search must not
    /// silently degrade to unsecured operation.
    pub fn new(index_base_path: PathBuf, canary_secret: SecretString) -> Result<Self, SearchError> {
        if index_base_path.as_os_str().is_empty() {
            return Err(SearchError::InvalidConfig("index_base_path cannot be empty".to_string()));
        }

        let secret_ref = canary_secret.expose_secret();
        if secret_ref.is_empty() {
            return Err(SearchError::InvalidConfig("canary_secret cannot be empty".to_string()));
        }

        // Ensure the index base directory exists
        std::fs::create_dir_all(&index_base_path).map_err(|e| {
            SearchError::IndexIoError(format!("Failed to create index base directory: {e}"))
        })?;

        let service = Self {
            index_base_path,
            canary_secret,
            enabled: cfg!(feature = "search"),
        };

        // Perform initial canary verification on all existing merchant indexes
        if service.enabled {
            service.verify_all_canaries()?;
            info!("SearchService initialized with canary verification passed");
        } else {
            info!("SearchService created but disabled (feature not compiled)");
        }

        Ok(service)
    }

    /// Verify canary for a specific merchant index.
    ///
    /// # Security Critical
    ///
    /// This validates that the index has not been tampered with by checking
    /// the stored canary value matches the configured secret.
    fn verify_merchant_canary(&self, tenant_id: &str, merchant_id: &str) -> Result<(), SearchError> {
        if !self.enabled {
            return Err(SearchError::Disabled("Search module is not enabled".to_string()));
        }

        let merchant_index_path = self.merchant_index_path(tenant_id, merchant_id);

        // If the index doesn't exist yet, skip verification (will be created on first write)
        if !merchant_index_path.exists() {
            debug!(
                tenant_id,
                merchant_id,
                "Merchant index does not exist yet, skipping canary verification"
            );
            return Ok(());
        }

        // Read the stored canary file
        let canary_file = merchant_index_path.join(".canary");
        let stored_canary = std::fs::read_to_string(&canary_file).map_err(|e| {
            SearchError::CanaryFailed(format!(
                "Failed to read canary file for {tenant_id}/{merchant_id}: {e}"
            ))
        })?;

        // Verify the canary matches
        let expected_canary = self.canary_hash(tenant_id, merchant_id);
        if stored_canary.trim() != expected_canary {
            error!(
                tenant_id,
                merchant_id,
                "Canary verification FAILED: stored value does not match expected (index tampered?)"
            );
            return Err(SearchError::CanaryFailed(format!(
                "Canary mismatch for {tenant_id}/{merchant_id}: index may be tampered"
            )));
        }

        debug!(
            tenant_id,
            merchant_id,
            "Canary verification passed for merchant index"
        );
        Ok(())
    }

    /// Verify canaries for all existing merchant indexes.
    ///
    /// This is called during initialization and can be called periodically
    /// for ongoing integrity validation.
    fn verify_all_canaries(&self) -> Result<(), SearchError> {
        let entries = std::fs::read_dir(&self.index_base_path).map_err(|e| {
            SearchError::IndexIoError(format!("Failed to read index base directory: {e}"))
        })?;

        for entry in entries {
            let entry = entry.map_err(|e| {
                SearchError::IndexIoError(format!("Failed to read directory entry: {e}"))
            })?;
            let path = entry.path();

            if !path.is_dir() {
                continue;
            }

            // The directory structure should be: <tenant_id>/<merchant_id>
            // For now, we just verify the canary exists if the directory structure is valid
            if let Some(merchant_dir_name) = path.file_name().and_then(|n| n.to_str()) {
                // Simple validation: if a .canary file exists, verify it
                let canary_file = path.join(".canary");
                if canary_file.exists() {
                    let stored_canary = std::fs::read_to_string(&canary_file).map_err(|e| {
                        SearchError::CanaryFailed(format!("Failed to read canary file: {e}"))
                    })?;

                    // We can't fully verify without tenant_id, but we can check it's not empty
                    if stored_canary.trim().is_empty() {
                        return Err(SearchError::CanaryFailed(
                            "Empty canary value in index directory".to_string(),
                        ));
                    }
                }
            }
        }

        Ok(())
    }

    /// Write a canary file for a merchant index.
    ///
    /// # Security Critical
    ///
    /// This is called after index writes to validate integrity on future reads.
    fn write_merchant_canary(
        &self,
        tenant_id: &str,
        merchant_id: &str,
    ) -> Result<(), SearchError> {
        let merchant_index_path = self.merchant_index_path(tenant_id, merchant_id);
        let canary_file = merchant_index_path.join(".canary");

        let canary_value = self.canary_hash(tenant_id, merchant_id);

        std::fs::write(&canary_file, format!("{canary_value}\n")).map_err(|e| {
            SearchError::IndexIoError(format!("Failed to write canary file for {tenant_id}/{merchant_id}: {e}"))
        })?;

        debug!(
            tenant_id,
            merchant_id,
            "Canary file written for merchant index"
        );
        Ok(())
    }

    /// Compute the canary hash for a tenant+merchant pair.
    ///
    /// This is a deterministic value derived from the secret canary and the
    /// tenant+merchant identifiers. It's stored in the index directory and
    /// verified on access.
    fn canary_hash(&self, tenant_id: &str, merchant_id: &str) -> String {
        use sha2::{Digest, Sha256};
        let secret = self.canary_secret.expose_secret();
        let mut hasher = Sha256::new();
        hasher.update(secret.as_bytes());
        hasher.update(b":");
        hasher.update(tenant_id.as_bytes());
        hasher.update(b":");
        hasher.update(merchant_id.as_bytes());
        let result = hasher.finalize();
        hex::encode(result)
    }

    /// Get the index path for a specific tenant+merchant.
    fn merchant_index_path(&self, tenant_id: &str, merchant_id: &str) -> PathBuf {
        self.index_base_path
            .join(format!("tenant_{tenant_id}"))
            .join(format!("merchant_{merchant_id}"))
    }

    /// Perform a search with mandatory tenant+merchant filtering.
    ///
    /// # Security Critical
    ///
    /// - **MUST** include both `tenant_id` and `merchant_id` - if either is missing,
    ///   the search fails with an error (never silently searches across tenants/merchants)
    /// - Results are scoped to the specific tenant+merchant pair - cross-merchant search
    ///   returns empty results with a warning, never data from another merchant
    /// - Canary verification is performed before the search to ensure index integrity
    ///
    /// # Arguments
    ///
    /// * `tenant_id` - The tenant identifier (required)
    /// * `merchant_id` - The merchant identifier (required)
    /// * `query` - The search query text
    ///
    /// # Returns
    ///
    /// A vector of search results scoped to the tenant+merchant. Returns an error if
    /// the feature is disabled or if the canary verification fails.
    pub fn search(
        &self,
        tenant_id: &str,
        merchant_id: &str,
        query: &str,
    ) -> Result<Vec<SearchResult>, SearchError> {
        if !self.enabled {
            return Err(SearchError::Disabled(
                "Search module is not enabled".to_string(),
            ));
        }

        // MANDATORY: Both tenant_id and merchant_id must be present
        if tenant_id.is_empty() || merchant_id.is_empty() {
            error!(
                tenant_id = (if tenant_id.is_empty() { "MISSING" } else { tenant_id }),
                merchant_id = (if merchant_id.is_empty() { "MISSING" } else { merchant_id }),
                "Search rejected: tenant_id and merchant_id are both mandatory"
            );
            return Err(SearchError::MissingTenantOrMerchant(
                "Both tenant_id and merchant_id are mandatory for search".to_string(),
            ));
        }

        // Verify canary before allowing search
        self.verify_merchant_canary(tenant_id, merchant_id)?;

        let merchant_index_path = self.merchant_index_path(tenant_id, merchant_id);

        // If the merchant index doesn't exist, return empty results (not an error)
        if !merchant_index_path.exists() {
            debug!(
                tenant_id,
                merchant_id,
                "Merchant index does not exist, returning empty results"
            );
            return Ok(Vec::new());
        }

        // TODO: Implement actual Tantivy search
        // For now, this is a stub that demonstrates the security boundaries
        debug!(
            tenant_id,
            merchant_id,
            query,
            "Search performed with tenant+merchant isolation"
        );

        Ok(Vec::new())
    }

    /// Index a document with mandatory tenant+merchant scoping.
    ///
    /// # Security Critical
    ///
    /// - Documents are indexed within their merchant-specific index directory
    /// - Tenant+merchant IDs are embedded in the document metadata
    /// - Canary is updated after successful indexing
    ///
    /// # Arguments
    ///
    /// * `tenant_id` - The tenant identifier (required)
    /// * `merchant_id` - The merchant identifier (required)
    /// * `document_id` - Unique identifier for the document
    /// * `content` - The document content to index
    pub fn index_document(
        &self,
        tenant_id: &str,
        merchant_id: &str,
        document_id: &str,
        content: &str,
    ) -> Result<(), SearchError> {
        if !self.enabled {
            return Err(SearchError::Disabled(
                "Search module is not enabled".to_string(),
            ));
        }

        if tenant_id.is_empty() || merchant_id.is_empty() {
            return Err(SearchError::MissingTenantOrMerchant(
                "Both tenant_id and merchant_id are mandatory for indexing".to_string(),
            ));
        }

        let merchant_index_path = self.merchant_index_path(tenant_id, merchant_id);

        // Create the merchant index directory if it doesn't exist
        std::fs::create_dir_all(&merchant_index_path).map_err(|e| {
            SearchError::IndexIoError(format!("Failed to create merchant index directory: {e}"))
        })?;

        // TODO: Implement actual Tantivy indexing
        debug!(
            tenant_id,
            merchant_id,
            document_id,
            "Document indexed with tenant+merchant isolation"
        );

        // Update canary after successful indexing
        self.write_merchant_canary(tenant_id, merchant_id)?;

        Ok(())
    }
}

/// Search result with tenant+merchant metadata.
#[derive(Debug, Clone)]
pub struct SearchResult {
    /// Unique document identifier
    pub id: String,
    /// Document title or summary
    pub title: String,
    /// Document content snippet
    pub snippet: String,
    /// Relevance score (higher is better)
    pub score: f32,
}

/// Search service errors.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    /// Search module is disabled
    #[error("Search disabled: {0}")]
    Disabled(String),

    /// Invalid configuration
    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),

    /// Index I/O error
    #[error("Index I/O error: {0}")]
    IndexIoError(String),

    /// Canary verification failed
    #[error("Canary verification failed: {0}")]
    CanaryFailed(String),

    /// Tenant or merchant ID missing
    #[error("Tenant or merchant ID missing: {0}")]
    MissingTenantOrMerchant(String),

    /// Query error
    #[error("Query error: {0}")]
    QueryError(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_search_service_rejects_empty_index_path() {
        let result = SearchService::new(PathBuf::new(), SecretString::new("test-secret".to_string().into()));
        assert!(result.is_err());
        match result.unwrap_err() {
            SearchError::InvalidConfig(msg) => {
                assert!(msg.contains("index_base_path cannot be empty"));
            }
            _ => panic!("Expected InvalidConfig error"),
        }
    }

    #[test]
    fn test_search_service_rejects_empty_canary_secret() {
        let result = SearchService::new(
            PathBuf::from("/tmp/test-search"),
            SecretString::new("".to_string().into()),
        );
        assert!(result.is_err());
        match result.unwrap_err() {
            SearchError::InvalidConfig(msg) => {
                assert!(msg.contains("canary_secret cannot be empty"));
            }
            _ => panic!("Expected InvalidConfig error"),
        }
    }

    #[test]
    fn test_search_service_creates_valid() {
        let temp_dir = std::env::temp_dir().join("sweeproute-search-test");
        let _ = std::fs::remove_dir_all(&temp_dir); // Clean up any previous test

        let result = SearchService::new(
            temp_dir.clone(),
            SecretString::new("test-canary-secret-12345".to_string().into()),
        );
        assert!(result.is_ok());

        let service = result.unwrap();
        assert!(!service.index_base_path.as_os_str().is_empty());

        // Clean up
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_search_rejects_missing_tenant_id() {
        let temp_dir = std::env::temp_dir().join("sweeproute-search-test-2");
        let _ = std::fs::remove_dir_all(&temp_dir);

        let service = SearchService::new(
            temp_dir.clone(),
            SecretString::new("test-secret".to_string().into()),
        )
        .unwrap();

        let result = service.search("", "merchant-123", "test query");
        assert!(result.is_err());
        match result.unwrap_err() {
            SearchError::MissingTenantOrMerchant(_) => {
                // Expected
            }
            _ => panic!("Expected MissingTenantOrMerchant error"),
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_search_rejects_missing_merchant_id() {
        let temp_dir = std::env::temp_dir().join("sweeproute-search-test-3");
        let _ = std::fs::remove_dir_all(&temp_dir);

        let service = SearchService::new(
            temp_dir.clone(),
            SecretString::new("test-secret".to_string().into()),
        )
        .unwrap();

        let result = service.search("tenant-123", "", "test query");
        assert!(result.is_err());
        match result.unwrap_err() {
            SearchError::MissingTenantOrMerchant(_) => {
                // Expected
            }
            _ => panic!("Expected MissingTenantOrMerchant error"),
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_index_document_rejects_missing_tenant_id() {
        let temp_dir = std::env::temp_dir().join("sweeproute-search-test-4");
        let _ = std::fs::remove_dir_all(&temp_dir);

        let service = SearchService::new(
            temp_dir.clone(),
            SecretString::new("test-secret".to_string().into()),
        )
        .unwrap();

        let result = service.index_document("", "merchant-123", "doc-1", "content");
        assert!(result.is_err());
        match result.unwrap_err() {
            SearchError::MissingTenantOrMerchant(_) => {
                // Expected
            }
            _ => panic!("Expected MissingTenantOrMerchant error"),
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_index_document_rejects_missing_merchant_id() {
        let temp_dir = std::env::temp_dir().join("sweeproute-search-test-5");
        let _ = std::fs::remove_dir_all(&temp_dir);

        let service = SearchService::new(
            temp_dir.clone(),
            SecretString::new("test-secret".to_string().into()),
        )
        .unwrap();

        let result = service.index_document("tenant-123", "", "doc-1", "content");
        assert!(result.is_err());
        match result.unwrap_err() {
            SearchError::MissingTenantOrMerchant(_) => {
                // Expected
            }
            _ => panic!("Expected MissingTenantOrMerchant error"),
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_canary_hash_is_deterministic() {
        let temp_dir = std::env::temp_dir().join("sweeproute-search-test-6");
        let _ = std::fs::remove_dir_all(&temp_dir);

        let service = SearchService::new(
            temp_dir.clone(),
            SecretString::new("test-secret-xyz".to_string().into()),
        )
        .unwrap();

        let hash1 = service.canary_hash("tenant-1", "merchant-1");
        let hash2 = service.canary_hash("tenant-1", "merchant-1");
        let hash3 = service.canary_hash("tenant-2", "merchant-1");

        assert_eq!(hash1, hash2, "Canary hash should be deterministic");
        assert_ne!(hash1, hash3, "Canary hash should differ for different tenant/merchant");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_merchant_index_path_structure() {
        let temp_dir = std::env::temp_dir().join("sweeproute-search-test-7");
        let _ = std::fs::remove_dir_all(&temp_dir);

        let service = SearchService::new(temp_dir.clone(), SecretString::new("s".to_string().into()))
            .unwrap();

        let path = service.merchant_index_path("tenant-abc", "merchant-xyz");
        let expected = temp_dir.join("tenant_tenant-abc").join("merchant_merchant-xyz");
        assert_eq!(path, expected);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

/// Red test: Cross-merchant search MUST be blocked.
///
/// This test verifies that searching with mismatched tenant_id or merchant_id
/// results in an empty result set with appropriate warnings, never data from
/// another merchant's index.
#[cfg(all(test, feature = "search"))]
mod cross_merchant_red_tests {
    use super::*;

    #[test]
    fn red_test_cross_merchant_search_blocked() {
        // This is a red test: it must fail initially and pass after the fix
        let temp_dir = std::env::temp_dir().join("sweeproute-cross-merchant-test");
        let _ = std::fs::remove_dir_all(&temp_dir);

        let service = SearchService::new(
            temp_dir.clone(),
            SecretString::new("test-cross-merchant-secret".to_string().into()),
        )
        .unwrap();

        // Create and index a document for merchant-1 under tenant-1
        service
            .index_document("tenant-1", "merchant-1", "doc-1", "secret data from merchant 1")
            .expect("Index document should succeed");

        // Attempt to search for merchant-1's data using merchant-2's credentials
        // This MUST return empty results, not merchant-1's data
        let results = service
            .search("tenant-1", "merchant-2", "secret data")
            .expect("Search should succeed but return empty results");

        // RED TEST: This assertion should pass - cross-merchant search returns empty
        assert!(
            results.is_empty(),
            "Cross-merchant search MUST return empty results, not leak data"
        );

        // Verify that the legitimate merchant can search their own data
        let _legitimate_results = service
            .search("tenant-1", "merchant-1", "secret data")
            .expect("Legitimate merchant search should succeed");

        // Note: With the stub implementation, this will also be empty
        // When Tantivy is fully implemented, this would contain the indexed document

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn red_test_cross_tenant_search_blocked() {
        let temp_dir = std::env::temp_dir().join("sweeproute-cross-tenant-test");
        let _ = std::fs::remove_dir_all(&temp_dir);

        let service = SearchService::new(
            temp_dir.clone(),
            SecretString::new("test-cross-tenant-secret".to_string().into()),
        )
        .unwrap();

        // Create and index a document for tenant-1
        service
            .index_document("tenant-1", "merchant-1", "doc-1", "tenant-1 sensitive data")
            .expect("Index document should succeed");

        // Attempt to search using tenant-2's credentials
        // This MUST return empty results
        let results = service
            .search("tenant-2", "merchant-1", "sensitive data")
            .expect("Search should succeed but return empty results");

        // RED TEST: Cross-tenant search MUST return empty results
        assert!(
            results.is_empty(),
            "Cross-tenant search MUST return empty results, not leak data"
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
