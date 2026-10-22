pub(crate) mod json;
mod security;

use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::get};
use chrono::Utc;
use serde_json::json;

pub use security::Security;

#[derive(Clone)]
pub struct ApiState {
	pub database: sqlx::PgPool,
	pub auth: crate::auth::request::RequestAuth,
	pub rate_limit_secret: String,
	pub cache: Option<std::sync::Arc<dyn crate::cache::Store>>,
	pub objects: Option<std::sync::Arc<crate::object_store::FileBlobStore>>,
	pub converter: Option<std::sync::Arc<crate::converter_client::Converter>>,
	pub payments: Option<std::sync::Arc<crate::payments::PaymentsClient>>,
	pub stock: Option<std::sync::Arc<crate::photos::Stock>>,
}

/// Development-only partial router. Other application routes have not been ported.
pub fn router(security: Security) -> Router {
	security.apply(routes())
}

pub fn router_with_database(security: Security, state: ApiState) -> Router {
	security.apply(
		routes()
			.merge(crate::auth::http::router(state.clone()))
			.merge(crate::billing::router(state.clone()))
			.merge(crate::presentations::router(state.clone()))
			.merge(crate::card_documents::router(state.clone()))
			.merge(crate::shares::router(state.clone()))
			.merge(crate::shared_presentations::router(state.clone()))
			.merge(crate::asset_reads::router(state.clone()))
			.merge(crate::ai::router(state.clone()))
			.merge(crate::payments::router(state.clone()))
			.merge(crate::document_mutations::router(state.clone()))
			.merge(crate::photos::router(state.clone()))
			.merge(crate::export::router(state.clone()))
			.merge(crate::feedback::router(state))
			.method_not_allowed_fallback(not_found),
	)
}

fn routes() -> Router {
	Router::new()
		.route("/health", get(health))
		.fallback(not_found)
		.method_not_allowed_fallback(not_found)
}

async fn health() -> impl IntoResponse {
	Json(json!({"status": "ok", "timestamp": crate::rfc3339_nano(Utc::now())}))
}

async fn not_found() -> impl IntoResponse {
	error(StatusCode::NOT_FOUND, "Resource not found")
}

pub(super) fn error(status: StatusCode, message: &str) -> axum::response::Response {
	// Go's json.Encoder adds a newline for JSON errors.
	let body = format!("{}\n", json!({"error": {"message": message}}));
	(status, [("content-type", "application/json")], body).into_response()
}
