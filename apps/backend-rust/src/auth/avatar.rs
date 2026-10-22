//! Uploaded avatars use PostgreSQL and the same immutable public image URLs as Go.

use axum::{Router, body::Body, extract::{DefaultBodyLimit, Multipart, Path, State}, http::{HeaderMap, StatusCode}, response::{IntoResponse, Response}, routing::{get, post}};
use serde_json::json;

use super::{accounts::{Error, error, input}, http::{authenticate, response}};
use crate::http::ApiState;

const MAX: usize = 800 << 10;
const REQUEST_MAX: usize = MAX + (128 << 10);

pub(super) fn base_url() -> String {
	let value = std::env::var("BASE_URL").unwrap_or_default();
	let value = value.trim().trim_end_matches('/');
	if value.is_empty() { "http://localhost:8000".into() } else { value.into() }
}
pub(super) fn routes(state: ApiState) -> Router<ApiState> {
	Router::new()
		.route("/profile/avatar",post(set_url))
		.route("/profile/avatar/upload",post(upload))
		.route_layer(axum::middleware::from_fn_with_state(state,super::sign_in::protect))
		.route("/profile/avatar/image/{id}",get(image))
		.layer(DefaultBodyLimit::max(REQUEST_MAX))
}
async fn set_url(State(state): State<ApiState>, headers: HeaderMap, body: Body) -> Response {
	let Some((_,user)) = authenticate(&state,&headers).await else { return error(StatusCode::UNAUTHORIZED,"Unauthorized"); };
	let input = match input::<8>(body).await { Ok(value) => value, Err(reply) => return reply };
	let image = input.text("imageurl").trim();
	// Go accepts an HTTPS URL with any nonempty authority, without credentials.
	let valid = reqwest::Url::parse(image).is_ok_and(|url| url.scheme() == "https" && url.has_host() && url.username().is_empty() && url.password().is_none());
	if !valid || image.len() > 2048 || image.chars().any(|ch| ch <= '\u{1f}' || ch == '\u{7f}') { return error(StatusCode::BAD_REQUEST,"image URL must be a valid HTTPS URL without credentials"); }
	let result = async {
		let mut tx = state.database.begin().await?;
		sqlx::query!("DELETE FROM avatar_images WHERE user_id = $1",user.id).execute(&mut *tx).await?;
		let row = sqlx::query!("UPDATE users SET image = $2, updated_at = NOW() WHERE id = $1 RETURNING id, image",user.id,image).fetch_one(&mut *tx).await?;
		tx.commit().await?; Ok::<_,Error>(json!({"user":{"id":row.id,"image":row.image}}))
	}.await;
	match result { Ok(value) => response(value), Err(error) => error.response() }
}
fn image_type(data: &[u8]) -> Result<&'static str,Error> {
	if data.is_empty() { return Err(Error::Message("choose an image file to upload".into())); }
	if data.len() > MAX { return Err(Error::Message("image must be smaller than 800 KB".into())); }
	// Match net/http.DetectContentType's signatures rather than decoding the image.
	if data.starts_with(b"\x89PNG\r\n\x1a\n") { return Ok("image/png"); }
	if data.starts_with(b"\xff\xd8\xff") { return Ok("image/jpeg"); }
	if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") { return Ok("image/gif"); }
	if data.len() >= 14 && &data[..4] == b"RIFF" && &data[8..14] == b"WEBPVP" { return Ok("image/webp"); }
	Err(Error::Message("unsupported image format. Use PNG, JPEG, WebP, or GIF".into()))
}
async fn upload(State(state): State<ApiState>, headers: HeaderMap, request: axum::extract::Request) -> Response {
	let Some((_,user)) = authenticate(&state,&headers).await else { return error(StatusCode::UNAUTHORIZED,"Unauthorized"); };
	// Authenticate before parsing so malformed unauthenticated uploads stay 401.
	let mut multipart = match <Multipart as axum::extract::FromRequest<ApiState>>::from_request(request,&state).await {
		Ok(value) => value,
		Err(_) => return error(StatusCode::BAD_REQUEST,"Invalid image upload"),
	};
	let mut chosen = None;
	loop {
		let field = match multipart.next_field().await { Ok(Some(value)) => value, Ok(None) => break, Err(error_value) => return multipart_error(error_value) };
		let is_file = field.name() == Some("file") && field.file_name().is_some();
		let bytes = match field.bytes().await { Ok(value) => value, Err(error_value) => return multipart_error(error_value) };
		if is_file && chosen.is_none() { chosen = Some(bytes); }
	}
	let Some(data) = chosen else { return error(StatusCode::BAD_REQUEST,"Choose an image file to upload"); };
	if data.len() > MAX { return error(StatusCode::PAYLOAD_TOO_LARGE,"Image must be smaller than 800 KB"); }
	let content_type = match image_type(&data) { Ok(value) => value, Err(error) => return error.response() };
	let id = uuid::Uuid::new_v4().to_string(); let public_url = format!("{}/profile/avatar/image/{id}",base_url());
	let result = async {
		let mut tx = state.database.begin().await?;
		sqlx::query!("INSERT INTO avatar_images (id, user_id, content_type, data, created_at) VALUES ($1,$2,$3,$4,NOW()) ON CONFLICT (user_id) DO UPDATE SET id = EXCLUDED.id, content_type = EXCLUDED.content_type, data = EXCLUDED.data, created_at = EXCLUDED.created_at",id,user.id,content_type,data.as_ref()).execute(&mut *tx).await?;
		let row = sqlx::query!("UPDATE users SET image = $2, updated_at = NOW() WHERE id = $1 RETURNING id, image",user.id,public_url).fetch_one(&mut *tx).await?;
		tx.commit().await?; Ok::<_,Error>(json!({"user":{"id":row.id,"image":row.image}}))
	}.await;
	match result { Ok(value) => response(value), Err(error) => error.response() }
}
fn multipart_error(value: axum::extract::multipart::MultipartError) -> Response {
	if value.status() == StatusCode::PAYLOAD_TOO_LARGE { error(StatusCode::PAYLOAD_TOO_LARGE,"Image must be smaller than 800 KB") } else { error(StatusCode::BAD_REQUEST,"Invalid image upload") }
}
async fn image(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
	let id = id.trim(); if id.is_empty() || id.len() > 128 { return error(StatusCode::NOT_FOUND,"Image not found"); }
	match sqlx::query!("SELECT content_type, data FROM avatar_images WHERE id = $1",id).fetch_optional(&state.database).await {
		Ok(Some(row)) => ([("content-type",row.content_type),("content-length",row.data.len().to_string()),("cache-control","public, max-age=31536000, immutable".into()),("content-disposition","inline".into()),("x-content-type-options","nosniff".into())],row.data).into_response(),
		Ok(None) => error(StatusCode::NOT_FOUND,"Image not found"),
		Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR,"Unable to load image"),
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn image_sniffing_matches_go_signatures() {
		for (bytes,expected) in [(b"\x89PNG\r\n\x1a\n".as_slice(),"image/png"),(b"\xff\xd8\xff".as_slice(),"image/jpeg"),(b"GIF89a".as_slice(),"image/gif"),(b"RIFF\0\0\0\0WEBPVP".as_slice(),"image/webp")] { assert_eq!(image_type(bytes).unwrap(),expected); }
		assert!(image_type(b"<svg></svg>").is_err());
		assert!(image_type(b"").is_err());
		assert!(image_type(&vec![0;MAX+1]).is_err());
	}
}
