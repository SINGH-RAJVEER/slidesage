//! Owner-only editable PowerPoint downloads from the current saved revision.
use std::{collections::BTreeMap, time::Duration};

use axum::{
	Router,
	body::Body,
	extract::{Path, State},
	http::{HeaderMap, StatusCode},
	response::Response,
	routing::get,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{json, value::RawValue};
use tokio::io::AsyncReadExt;

use crate::{
	card_documents::{ReadError, read_document, referenced_assets, response},
	converter_client::{ExportAsset, ExportSource},
	http::ApiState,
};

pub fn router(state: ApiState) -> Router {
	Router::new()
		.route("/presentations/{id}/export/pptx", get(download))
		.with_state(state)
}

fn error(status: StatusCode, message: &str) -> Response {
	response(status, json!({"error":{"message":message}}))
}
fn failure(detail: impl std::fmt::Display) -> Response {
	eprintln!("export presentation: {detail}");
	error(StatusCode::INTERNAL_SERVER_ERROR, "Unable to load the presentation")
}

async fn download(
	State(state): State<ApiState>,
	Path(id): Path<String>,
	headers: HeaderMap,
) -> Response {
	let Some(user) = state.auth.user_id(&headers).filter(|id| !id.trim().is_empty()) else {
		return error(StatusCode::UNAUTHORIZED, "Authentication required");
	};
	match sqlx::query_scalar!("SELECT user_id FROM presentations WHERE id = $1", id)
		.fetch_optional(&state.database).await {
		Ok(Some(owner)) if owner == user => {},
		Ok(_) => return error(StatusCode::NOT_FOUND, "Presentation not found"),
		Err(err) => return failure(err),
	}
	let Some(converter) = &state.converter else {
		return error(StatusCode::SERVICE_UNAVAILABLE, "Export is not available right now");
	};
	let document = match read_document(&state, &id, &user).await {
		Ok(document) => document,
		Err(ReadError::Missing) => return error(StatusCode::NOT_FOUND, "Presentation not found"),
		Err(ReadError::NoRevision) => return error(StatusCode::CONFLICT, "This presentation has no saved document yet"),
		Err(ReadError::Database(err)) => return failure(err),
		Err(ReadError::Invalid) => return failure("invalid saved document"),
	};
	let ids = match referenced_assets(document.get()) {
		Ok(ids) => ids,
		Err(_) => return failure("invalid document images"),
	};
	let rows = match sqlx::query!("SELECT sha256::text AS \"sha256!\", COALESCE(object_key, '') AS \"object_key!\", mime_type, COALESCE(byte_size, 0) AS \"byte_size!\", width, height, source::text AS \"source!\", COALESCE(remote_url, '') AS \"url!\" FROM card_assets WHERE presentation_id = $1 AND sha256 = ANY($2)", id, &ids).fetch_all(&state.database).await {
		Ok(rows) => rows,
		Err(err) => return failure(err),
	};
	let mut assets = BTreeMap::new();
	let mut total = 0;
	for row in rows {
		let (data, mime, width, height) = if row.url.is_empty() {
			let result = async {
				let store = state.objects.as_ref().ok_or_else(|| std::io::Error::other("image storage is not configured"))?;
				let file = store.open(&row.object_key).await?;
				let mut data = Vec::new();
				// A mismatched file must fail without reading unbounded bytes.
				file.take(row.byte_size.max(0) as u64 + 1).read_to_end(&mut data).await?;
				if data.len() as i64 != row.byte_size {
					return Err(std::io::Error::other("image byte size does not match metadata"));
				}
				Ok::<_, std::io::Error>(data)
			}.await;
			let data = match result { Ok(data) => data, Err(err) => return failure(err) };
			(data, row.mime_type, row.width, row.height)
		} else {
			match hotlink(&row.url).await {
				Ok(image) => (image.bytes, image.mime.to_owned(), image.width as i32, image.height as i32),
				Err(err) => {
					eprintln!("fetch photo for export: {err}");
					return error(StatusCode::BAD_GATEWAY, "A photo in this presentation could not be fetched from its library. Try again shortly.");
				}
			}
		};
		total += data.len();
		if total > 64 << 20 {
			return error(StatusCode::PAYLOAD_TOO_LARGE, "This presentation's images are too large to export");
		}
		let source = serde_json::from_str::<Box<RawValue>>(&row.source).ok();
		assets.insert(row.sha256, ExportAsset { mime_type: mime, width, height, data: STANDARD.encode(data), source });
	}
	let raw = match sqlx::query_scalar!("SELECT COALESCE(slides_data->'sources', '[]'::jsonb)::text AS \"sources!\" FROM presentations WHERE id = $1", id).fetch_one(&state.database).await {
		Ok(raw) => raw,
		Err(err) => return failure(err),
	};
	// Go retains successfully decoded earlier slice elements on a type error.
	let sources = sources(&raw);
	let (file, issue) = match converter.pptx(&document, &assets, &sources).await {
		Ok(result) => result,
		Err(err) => {
			eprintln!("export converter: {err}");
			return error(StatusCode::BAD_GATEWAY, "The presentation could not be exported. Try again.");
		}
	};
	if issue.is_some() {
		return error(StatusCode::UNPROCESSABLE_ENTITY, "The presentation could not be exported");
	}
	let value: serde_json::Value = serde_json::from_str(document.get()).unwrap_or_default();
	let disposition = content_disposition(value["title"].as_str().unwrap_or_default());
	Response::builder().status(StatusCode::OK)
		.header("content-type", "application/vnd.openxmlformats-officedocument.presentationml.presentation")
		.header("content-length", file.len())
		.header("content-disposition", disposition)
		.header("cache-control", "private, no-store")
		.header("x-content-type-options", "nosniff")
		.body(Body::from(file)).unwrap()
}

fn sources(raw: &str) -> Vec<ExportSource> {
	let Ok(values) = serde_json::from_str::<Vec<serde_json::Value>>(raw) else { return Vec::new(); };
	values.into_iter().map(|value| ExportSource {
		url: value.get("url").and_then(|v| v.as_str()).unwrap_or_default().to_owned(),
		title: value.get("title").and_then(|v| v.as_str()).unwrap_or_default().to_owned(),
	}).collect()
}

fn allowed_hotlink(target: &reqwest::Url) -> bool {
	target.scheme() == "https" && target.host_str() == Some("images.unsplash.com") && target.port().is_none()
}
async fn hotlink(url: &str) -> Result<crate::photos::normalize::Normalized, Box<dyn std::error::Error + Send + Sync>> {
	let target = reqwest::Url::parse(url)?;
	if !allowed_hotlink(&target) { return Err("photo host is not allowed".into()); }
	let client = reqwest::Client::builder().timeout(Duration::from_secs(20))
		.redirect(reqwest::redirect::Policy::custom(|attempt| {
			if attempt.previous().len() >= 3 || !allowed_hotlink(attempt.url()) {
				attempt.error("photo redirect is not allowed")
			} else { attempt.follow() }
		})).build()?;
	let mut response = client.get(target).send().await?;
	if response.status() != StatusCode::OK { return Err("photo download failed".into()); }
	let mut bytes = Vec::new();
	while let Some(chunk) = response.chunk().await? {
		if bytes.len() + chunk.len() > 15 << 20 { return Err("photo is too large".into()); }
		bytes.extend_from_slice(&chunk);
	}
	crate::photos::normalize::normalize(bytes).await.map_err(|err| err.to_string().into())
}

fn content_disposition(title: &str) -> String {
	let mut name = title.split(|c: char| c.is_whitespace() || c.is_control() || "/\\:*?\"<>|".contains(c))
		.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
	if name.is_empty() { name = "Presentation".into(); }
	name = name.chars().take(100).collect::<String>().trim().to_owned();
	let fallback: String = name.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c } else { '_' }).collect();
	let escaped = name.as_bytes().iter().map(|&byte| {
		if byte.is_ascii_alphanumeric() || b"-_.~$&+:=@".contains(&byte) { (byte as char).to_string() } else { format!("%{byte:02X}") }
	}).collect::<String>();
	format!("attachment; filename=\"{fallback}.pptx\"; filename*=UTF-8''{escaped}.pptx")
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn names_and_remote_host_policy_match_go() {
		assert_eq!(content_disposition("Grid: storage / 2026"), "attachment; filename=\"Grid storage 2026.pptx\"; filename*=UTF-8''Grid%20storage%202026.pptx");
		assert_eq!(content_disposition("Café \"plans\"\n"), "attachment; filename=\"Caf_ plans.pptx\"; filename*=UTF-8''Caf%C3%A9%20plans.pptx");
		assert_eq!(content_disposition(""), "attachment; filename=\"Presentation.pptx\"; filename*=UTF-8''Presentation.pptx");
		for url in ["http://images.unsplash.com/photo", "https://example.com/photo", "https://images.unsplash.com:444/photo", "http://127.0.0.1/photo"] {
			assert!(!allowed_hotlink(&reqwest::Url::parse(url).unwrap()));
		}
		assert!(allowed_hotlink(&reqwest::Url::parse("https://images.unsplash.com/photo").unwrap()));
	}
}
