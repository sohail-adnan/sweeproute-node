//! OpenAPI boundary (N-O1, Stage 1): the node's APIs are exposed
//! through the utoipa axum integration, so the routes the node
//! runs and the OpenAPI document it serves are one source.
//!
//! Stage 1 converts the merchant invoice/checkout family end to
//! end: `POST /api/v1/invoices` (API key), `POST` and `GET
//! /api/payments` (session), and the public checkout reads
//! `GET /api/checkout/{id}` and `GET /api/checkout/{id}/qr.svg`.
//! Those handlers are registered only through `routes!` below —
//! there is no second `.route(...)` registration for them — and
//! the merged document is served live at [`DOCUMENT_PATH`].
//! The remaining route families stay on plain axum registration
//! until their stage converts them (plan in docs/OPENAPI.md);
//! the coverage denominator is the route-coverage gate's total.
//!
//! No feature flag gates this module: the December design's
//! default-off flag is superseded by Sohail's 2027-01-02
//! amendment — a served node always carries the live document.
//! No hand-rolled OpenAPI serializer exists here; the document is
//! the utoipa-generated value, serialized by serde_json.

use std::sync::Arc;

use axum::{extract::State, routing::get, Json, Router};
use serde::Serialize;
use serde_json::Value;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, Http, HttpAuthScheme, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_axum::{router::OpenApiRouter, routes};

use super::NodeState;

/// API version carried in the document (`info.version`) and in
/// the versioned served paths (`/api/v1/...`).
pub(super) const API_VERSION: &str = "1.0.0";

/// Live path of the generated OpenAPI document on the running
/// node. Public and read-only: the document contains no secret
/// values (canary-tested below).
pub(super) const DOCUMENT_PATH: &str = "/api/v1/openapi.json";

/// Security schemes as the routes actually apply them: the
/// merchant API authenticates with the `X-API-Key` header
/// (`create_payment_via_api_key` reads exactly that header), and
/// session routes authenticate with a bearer session token
/// (`require_auth` reads `Authorization: Bearer ...`, or the same
/// token in the `sr_session` cookie).
struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "api_key",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::new("x-api-key"))),
        );
        components.add_security_scheme(
            "session_bearer",
            SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
        );
    }
}

/// Document shell: title, API version, tags and the security
/// schemes. Paths and component schemas arrive only by merging
/// the `OpenApiRouter` parts of converted families, so a route
/// that is not registered through the library is not documented.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "SweepRoute Node API",
        description = "Merchant invoice and checkout API of the SweepRoute node. Generated from the running code by utoipa; served live at /api/v1/openapi.json."
    ),
    modifiers(&SecurityAddon),
    components(responses(InvoiceCreatedResponse, ValidationErrorResponse)),
    tags(
        (name = "invoices", description = "Invoice creation and listing (merchant API key and operator session)"),
        (name = "checkout", description = "Public checkout reads for one payment")
    )
)]
pub(super) struct ApiDoc;

/// The document shell with no paths yet: the base every converted
/// family's document parts are merged into. The API version is
/// stamped here from [`API_VERSION`], its single home.
pub(super) fn base_document() -> utoipa::openapi::OpenApi {
    let mut doc = ApiDoc::openapi();
    doc.info.version = API_VERSION.to_string();
    doc
}

/// The converted Stage 1 family, registered once through
/// `routes!`, producing both the axum routes and their document
/// parts. `invoice` mirrors `Module::Invoice` (session invoice
/// routes plus the public checkout reads, `feature = "invoice"`
/// builds only) and `merchant_api` mirrors `Module::MerchantApi`
/// (API-key invoice creation at the already-versioned
/// `/api/v1/invoices` path). One `routes!` group per path:
/// utoipa-axum combines the handlers of a group into one
/// MethodRouter for that path, so GET+POST share `/api/payments`
/// while the checkout reads get their own groups.
pub(super) fn family_parts(
    invoice: bool,
    merchant_api: bool,
) -> (Router<Arc<NodeState>>, utoipa::openapi::OpenApi) {
    let mut router = OpenApiRouter::<Arc<NodeState>>::new();
    #[cfg(feature = "invoice")]
    if invoice {
        router = router
            .routes(routes!(
                super::checkout::list_payments,
                super::merchant::create_payment
            ))
            .routes(routes!(super::checkout::public_checkout))
            .routes(routes!(super::checkout::public_checkout_qr_svg));
    }
    #[cfg(not(feature = "invoice"))]
    let _ = invoice;
    if merchant_api {
        router = router.routes(routes!(super::merchant::create_payment_via_api_key));
    }
    router.split_for_parts()
}

async fn serve_document(State(doc): State<Arc<Value>>) -> Json<Value> {
    Json((*doc).clone())
}

/// Mount the live document route on the node's router. The
/// document value is rendered once at router build time from the
/// merged family parts, so what is served is exactly what the
/// anti-drift gate checks in tests.
pub(super) fn mount_document<S>(router: Router<S>, doc: &utoipa::openapi::OpenApi) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    // The served path is DOCUMENT_PATH; the literal is spelled
    // out because the route-coverage gate extracts literal
    // `.route(...)` paths only, and this assertion keeps the two
    // from drifting.
    debug_assert_eq!(DOCUMENT_PATH, "/api/v1/openapi.json");
    let value = serde_json::to_value(doc).unwrap_or(Value::Null);
    let document_router = Router::new()
        .route("/api/v1/openapi.json", get(serve_document))
        .with_state(Arc::new(value));
    router.merge(document_router)
}

/// Response of both invoice-creation routes: the created payment
/// record (database-shaped, so it stays a generic object) plus
/// the hosted checkout URL. No secret fields exist on this shape:
/// creation responses never carry API keys or webhook secrets.
/// Registered once as a reusable component response.
#[derive(Serialize, utoipa::ToSchema, schemars::JsonSchema, utoipa::ToResponse)]
#[response(description = "Invoice created")]
pub(super) struct InvoiceCreatedResponse {
    /// The created payment record.
    pub payment: Value,
    /// Hosted checkout path for the payment.
    #[serde(rename = "checkoutUrl")]
    pub checkout_url: String,
}

/// Response of `GET /api/payments`.
#[derive(Serialize, utoipa::ToSchema, schemars::JsonSchema)]
pub(super) struct PaymentListResponse {
    /// Payment records visible to the session.
    pub payments: Vec<Value>,
}

/// Response of `GET /api/checkout/{id}`.
#[derive(Serialize, utoipa::ToSchema, schemars::JsonSchema)]
pub(super) struct CheckoutResponse {
    /// Public checkout view of the payment, including the
    /// server-computed remaining amount.
    pub payment: Value,
}

/// The node's long-standing single-message error shape
/// (`session::err`): `{ "error": "..." }`.
#[derive(Serialize, utoipa::ToSchema, schemars::JsonSchema)]
pub(super) struct ErrorResponse {
    /// Human-readable error message.
    pub error: String,
}

/// One field failure in the stable boundary-validation shape.
#[derive(Serialize, utoipa::ToSchema, schemars::JsonSchema)]
pub(super) struct ValidationFieldError {
    /// Wire (camelCase) field name that failed validation.
    pub field: String,
    /// Stable machine code for the failure class.
    pub code: String,
    /// Rule message; never echoes the rejected value.
    pub message: String,
}

/// HTTP 422 body of the converted family, produced by
/// `crate::validation::validation_error_body` from the garde
/// report: `{ "errors": [{ "field", "code", "message" }] }`.
/// Registered once as a reusable component response.
#[derive(Serialize, utoipa::ToSchema, schemars::JsonSchema, utoipa::ToResponse)]
#[response(description = "Boundary validation failed (stable field/code/message shape)")]
pub(super) struct ValidationErrorResponse {
    /// One entry per failed field rule, in field order.
    pub errors: Vec<ValidationFieldError>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    /// The Stage 1 document: base shell plus both converted
    /// families' parts, merged exactly as `build_router` merges
    /// them.
    fn stage1_document() -> utoipa::openapi::OpenApi {
        let mut doc = base_document();
        let (_, parts) = family_parts(true, true);
        doc.merge(parts);
        doc
    }

    fn operation<'a>(
        doc: &'a utoipa::openapi::OpenApi,
        path: &str,
        method: &str,
    ) -> &'a utoipa::openapi::path::Operation {
        let item = doc
            .paths
            .paths
            .get(path)
            .unwrap_or_else(|| panic!("document must contain path {path}"));
        match method {
            "get" => item.get.as_ref(),
            "post" => item.post.as_ref(),
            other => panic!("unsupported method {other}"),
        }
        .unwrap_or_else(|| panic!("document must contain {method} {path}"))
    }

    fn security_names(operation: &utoipa::openapi::path::Operation) -> Vec<String> {
        operation
            .security
            .as_ref()
            .map_or_else(Vec::default, |rules| {
                // SecurityRequirement's map is private; its serde
                // form is exactly `{ "<scheme>": [<scopes>] }`.
                rules
                    .iter()
                    .filter_map(|rule| serde_json::to_value(rule).ok())
                    .filter_map(|value| match value {
                        Value::Object(map) => Some(map.keys().cloned().collect::<Vec<_>>()),
                        _ => None,
                    })
                    .flatten()
                    .collect()
            })
    }

    #[test]
    fn document_carries_version_and_converted_family_paths() {
        let doc = stage1_document();
        assert_eq!(doc.info.version, API_VERSION);
        assert!(DOCUMENT_PATH.starts_with("/api/v1/"));
        for path in [
            "/api/v1/invoices",
            "/api/payments",
            "/api/checkout/{id}",
            "/api/checkout/{id}/qr.svg",
        ] {
            assert!(
                doc.paths.paths.contains_key(path),
                "document must contain converted path {path}"
            );
        }
        // The reusable component responses the creation routes
        // reference must be registered, or their $refs dangle.
        let text = serde_json::to_string(&doc).expect("document serializes");
        for reference in [
            "#/components/responses/InvoiceCreatedResponse",
            "#/components/responses/ValidationErrorResponse",
        ] {
            assert!(
                text.contains(reference),
                "document must reference reusable response {reference}"
            );
        }
        let components = doc.components.expect("document has components");
        assert!(components.responses.contains_key("InvoiceCreatedResponse"));
        assert!(components.responses.contains_key("ValidationErrorResponse"));
    }

    #[test]
    fn canary_secret_fields_absent_from_document() {
        let text = serde_json::to_string(&stage1_document()).expect("document serializes");
        // Secret fields are absent by construction: no converted
        // DTO declares one, and the generated document must prove
        // it. Canaries are JSON KEY forms (`"apiKey":`): a secret
        // field would appear as a schema property key. (The
        // security scheme's `"type": "apiKey"` keyword value and
        // the `x-api-key` header name are not fields.)
        for canary in [
            "\"apiKey\":",
            "\"webhookSecret\":",
            "\"privateKey\":",
            "\"sessionSecret\":",
            "\"secretKey\":",
            "\"password\":",
        ] {
            assert!(
                !text.contains(canary),
                "secret canary {canary} must be absent from the OpenAPI document"
            );
        }
    }

    #[test]
    fn declared_security_matches_applied_auth() {
        let doc = stage1_document();
        // API-key route: the handler reads the X-API-Key header.
        assert_eq!(
            security_names(operation(&doc, "/api/v1/invoices", "post")),
            ["api_key"]
        );
        // Session routes: the handlers call require_auth.
        assert_eq!(
            security_names(operation(&doc, "/api/payments", "post")),
            ["session_bearer"]
        );
        assert_eq!(
            security_names(operation(&doc, "/api/payments", "get")),
            ["session_bearer"]
        );
        // Public checkout reads: no auth applied, none declared.
        assert_eq!(
            security_names(operation(&doc, "/api/checkout/{id}", "get")),
            Vec::<String>::new()
        );
        assert_eq!(
            security_names(operation(&doc, "/api/checkout/{id}/qr.svg", "get")),
            Vec::<String>::new()
        );
        // Both schemes are defined in components.
        let components = doc.components.expect("document has components");
        assert!(components.security_schemes.contains_key("api_key"));
        assert!(components.security_schemes.contains_key("session_bearer"));
    }

    fn schema_property_names(schema: &Value) -> Vec<String> {
        schema
            .get("properties")
            .and_then(Value::as_object)
            .map_or_else(Vec::default, |props| props.keys().cloned().collect())
    }

    #[test]
    fn schemars_and_utoipa_schemas_agree_on_converted_dtos() {
        // For every converted request DTO, the schemars schema and
        // the utoipa component schema must name the same fields:
        // two schema sources describing one struct cannot drift.
        let doc = stage1_document();
        let components = doc.components.expect("document has components");
        for name in ["ApiInvoiceReq", "CreatePaymentReq"] {
            let utoipa_schema = components
                .schemas
                .get(name)
                .unwrap_or_else(|| panic!("utoipa components must contain {name}"));
            let utoipa_json =
                serde_json::to_value(utoipa_schema).expect("utoipa schema serializes");
            let schemars_json = match name {
                "ApiInvoiceReq" => serde_json::to_value(schemars::schema_for!(
                    super::super::merchant::ApiInvoiceReq
                ))
                .expect("schemars schema serializes"),
                _ => serde_json::to_value(schemars::schema_for!(
                    super::super::terms::CreatePaymentReq
                ))
                .expect("schemars schema serializes"),
            };
            let mut utoipa_fields = schema_property_names(&utoipa_json);
            let mut schemars_fields = schema_property_names(&schemars_json);
            utoipa_fields.sort();
            schemars_fields.sort();
            assert_eq!(
                utoipa_fields, schemars_fields,
                "schemars and utoipa field sets must agree for {name}"
            );
            assert!(
                utoipa_fields.contains(&"baseAmount".to_string()),
                "{name} must expose baseAmount"
            );
        }
    }

    #[cfg(feature = "validation")]
    #[test]
    fn garde_validation_shape_matches_schema_and_never_echoes_values() {
        use garde::Validate;

        let body = super::super::merchant::ApiInvoiceReq {
            chain_id: 84532,
            order_id: String::new(),
            base_amount: "CANARY-SECRET-VALUE".to_string(),
            expires_minutes: 30,
        };
        let report = body
            .validate()
            .expect_err("invalid invoice request must be rejected at the boundary");
        let body = crate::validation::validation_error_body(report);
        let text = body.to_string();
        assert!(
            !text.contains("CANARY-SECRET-VALUE"),
            "validation errors must never echo the rejected value"
        );
        let errors = body
            .get("errors")
            .and_then(Value::as_array)
            .expect("stable shape carries an errors array");
        assert_eq!(errors.len(), 2, "orderId and baseAmount both fail");
        for entry in errors {
            for key in ["field", "code", "message"] {
                assert!(
                    entry.get(key).and_then(Value::as_str).is_some(),
                    "every validation error entry carries {key}"
                );
            }
            let field = entry.get("field").and_then(Value::as_str).expect("field");
            assert!(
                ["orderId", "baseAmount"].contains(&field),
                "field names are the schema's wire names, got {field}"
            );
        }
    }

    #[tokio::test]
    async fn document_is_served_live_at_its_versioned_path() {
        let app = mount_document(Router::<()>::new(), &stage1_document());
        let response = app
            .oneshot(
                Request::builder()
                    .uri(DOCUMENT_PATH)
                    .body(Body::empty())
                    .expect("request builds"),
            )
            .await
            .expect("document route responds");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("document body reads");
        let served: Value = serde_json::from_slice(&bytes).expect("served document is JSON");
        assert_eq!(
            served.get("info").and_then(|i| i.get("version")),
            Some(&Value::String(API_VERSION.to_string()))
        );
        assert!(
            served
                .get("paths")
                .and_then(Value::as_object)
                .is_some_and(|paths| paths.contains_key("/api/v1/invoices")),
            "served document must contain the merchant API route"
        );
    }
}
