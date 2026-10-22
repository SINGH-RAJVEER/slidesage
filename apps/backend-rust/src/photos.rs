//! Private stock-photo search and bounded image uploads.
pub(crate) mod normalize;
mod stock;
pub use stock::Stock;

use crate::{card_documents::response, converter_client::AssetSource, http::ApiState};
use axum::{
	Router,
	body::Body,
	extract::{DefaultBodyLimit, FromRequest, Multipart, Path, RawQuery, State},
	http::{HeaderMap, Request, StatusCode},
	response::Response,
	routing::{get, post},
};
use serde::{
	Deserialize, Deserializer, Serialize,
	de::{MapAccess, Visitor},
};
use serde_json::{json, value::RawValue};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::OnceLock};
use tokio::sync::Semaphore;

const MAX_SOURCE: usize = 15 << 20;
const UPLOAD_ERROR: &str = "Upload a PNG, JPEG, WebP, or GIF image of at most 12000 pixels on a side. Very large images, especially progressive JPEGs, may need to be scaled down first";

pub fn router(state: ApiState) -> Router {
	Router::new()
		.route("/images/search", get(search))
		.route("/presentations/{id}/assets/stock", post(add_stock))
		.route("/presentations/{id}/assets/upload", post(upload))
		.layer(DefaultBodyLimit::max(MAX_SOURCE + (64 << 10)))
		.with_state(state)
}
fn error(status: StatusCode, message: &str) -> Response {
	response(status, json!({"error":{"message":message}}))
}
fn fail(action: &str, detail: impl std::fmt::Debug) -> Response {
	eprintln!("{action}: {detail:?}");
	error(
		StatusCode::INTERNAL_SERVER_ERROR,
		"Unable to load the presentation",
	)
}
async fn owned(state: &ApiState, id: &str, headers: &HeaderMap) -> Result<String, Response> {
	let Some(user) = state
		.auth
		.user_id(headers)
		.filter(|user| !user.trim().is_empty())
	else {
		return Err(error(StatusCode::UNAUTHORIZED, "Authentication required"));
	};
	if state.objects.is_none() {
		return Err(error(
			StatusCode::SERVICE_UNAVAILABLE,
			"Presentation storage is not configured",
		));
	}
	let status=sqlx::query_scalar!("SELECT COALESCE(slides_data->>'status','') AS \"status!\" FROM presentations WHERE id=$1 AND user_id=$2",id,user).fetch_optional(&state.database).await;
	match status {
		Ok(Some(status)) if status == "ready" => Ok(user),
		Ok(Some(_)) => Err(error(
			StatusCode::CONFLICT,
			"This presentation cannot be edited while it is generating or failed",
		)),
		_ => Err(error(StatusCode::NOT_FOUND, "Presentation not found")),
	}
}
fn parameters(raw: Option<String>) -> BTreeMap<String, String> {
	let mut values = BTreeMap::new();
	if let Some(raw) = raw {
		if let Ok(url) = reqwest::Url::parse(&format!("http://localhost/?{raw}")) {
			for (key, value) in url.query_pairs() {
				values
					.entry(key.into_owned())
					.or_insert_with(|| value.into_owned());
			}
		}
	}
	values
}
async fn search(
	State(state): State<ApiState>,
	headers: HeaderMap,
	RawQuery(raw): RawQuery,
) -> Response {
	if state
		.auth
		.user_id(&headers)
		.is_none_or(|user| user.trim().is_empty())
	{
		return error(StatusCode::UNAUTHORIZED, "Authentication required");
	}
	let input = parameters(raw);
	let Some(source) = state.stock.as_ref().filter(|_| {
		input
			.get("provider")
			.is_none_or(|provider| provider.is_empty() || provider == "unsplash")
	}) else {
		return error(
			StatusCode::SERVICE_UNAVAILABLE,
			"Photo search is not available",
		);
	};
	let query = input.get("q").map_or("", String::as_str).trim();
	if query.is_empty() || query.chars().count() > 100 {
		return error(StatusCode::BAD_REQUEST, "Search for 1-100 characters");
	}
	match source.search(query).await {
		Ok(photos) => response(
			StatusCode::OK,
			json!({"photos":photos,"provider":"unsplash","providers":["unsplash"]}),
		),
		Err(stock::Error::NotFound) => response(
			StatusCode::OK,
			json!({"photos":[],"provider":"unsplash","providers":["unsplash"]}),
		),
		Err(_) => error(
			StatusCode::SERVICE_UNAVAILABLE,
			"Photo search is unavailable right now. Try again shortly.",
		),
	}
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Asset {
	#[serde(skip)]
	id: String,
	#[serde(skip)]
	key: String,
	mime_type: &'static str,
	byte_size: i32,
	width: i32,
	height: i32,
	source: AssetSource,
	#[serde(skip_serializing_if = "String::is_empty")]
	url: String,
}
async fn record(state: &ApiState, id: &str, asset: Asset, alt: &str) -> Response {
	let source = serde_json::to_string(&asset.source).unwrap();
	let result=sqlx::query!("INSERT INTO card_assets(presentation_id,sha256,object_key,mime_type,byte_size,width,height,source,remote_url) VALUES($1,$2,NULLIF($3,''),$4,NULLIF($5,0),$6,$7,$8::text::jsonb,NULLIF($9,'')) ON CONFLICT(presentation_id,sha256) DO NOTHING",id,asset.id,asset.key,asset.mime_type,asset.byte_size,asset.width,asset.height,source,asset.url).execute(&state.database).await;
	if let Err(error) = result {
		return fail("record image asset", error);
	}
	response(
		StatusCode::CREATED,
		json!({"assetId":asset.id,"asset":asset,"alt":alt}),
	)
}

#[derive(Default)]
struct Input {
	provider: String,
	photo_id: String,
	query: String,
}
impl<'de> Deserialize<'de> for Input {
	fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
		struct Object;
		impl<'de> Visitor<'de> for Object {
			type Value = Input;
			fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
				f.write_str("an object")
			}
			fn visit_unit<E: serde::de::Error>(self) -> Result<Input, E> {
				Ok(Input::default())
			}
			fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Input, M::Error> {
				let mut input = Input::default();
				while let Some((key, raw)) = map.next_entry::<String, Box<RawValue>>()? {
					let key = key.replace('ſ', "s").replace('K', "k");
					let target = if key.eq_ignore_ascii_case("provider") {
						Some(&mut input.provider)
					} else if key.eq_ignore_ascii_case("photoId") {
						Some(&mut input.photo_id)
					} else if key.eq_ignore_ascii_case("query") {
						Some(&mut input.query)
					} else {
						None
					};
					if let Some(target) = target {
						if raw.get() != "null" {
							*target = serde_json::from_str(
								&crate::http::json::replace_lone_surrogates(raw.get()),
							)
							.map_err(serde::de::Error::custom)?;
						}
					}
				}
				Ok(input)
			}
		}
		decoder.deserialize_any(Object)
	}
}
async fn first_input(mut body: Body) -> Result<Input, ()> {
	use http_body_util::BodyExt;
	let mut raw = Vec::new();
	while raw.len() < 4096 {
		let Some(frame) = body.frame().await else {
			break;
		};
		let frame = frame.map_err(|_| ())?;
		if let Some(data) = frame.data_ref() {
			raw.extend_from_slice(&data[..data.len().min(4096 - raw.len())]);
		}
	}
	let text = String::from_utf8_lossy(&raw);
	let mut decoder = serde_json::Deserializer::from_str(&text);
	Input::deserialize(&mut decoder).map_err(|_| ())
}
async fn add_stock(
	State(state): State<ApiState>,
	Path(id): Path<String>,
	headers: HeaderMap,
	body: Body,
) -> Response {
	if let Err(response) = owned(&state, &id, &headers).await {
		return response;
	}
	let input = match first_input(body).await {
		Ok(input) if !input.provider.is_empty() && !input.photo_id.is_empty() => input,
		_ => return error(StatusCode::BAD_REQUEST, "Request must name a photo"),
	};
	let Some(source) = state
		.stock
		.as_ref()
		.filter(|_| input.provider == "unsplash")
	else {
		return error(
			StatusCode::SERVICE_UNAVAILABLE,
			"Photo search is not available",
		);
	};
	let photo = match source.photo(&input.photo_id).await {
		Ok(photo) => photo,
		Err(stock::Error::NotFound) => return error(StatusCode::NOT_FOUND, "Photo not found"),
		Err(_) => {
			return error(
				StatusCode::SERVICE_UNAVAILABLE,
				"The photo could not be fetched. Try again shortly.",
			);
		}
	};
	if source.use_photo(&photo).await.is_err() {
		return error(
			StatusCode::SERVICE_UNAVAILABLE,
			"The photo could not be fetched. Try again shortly.",
		);
	}
	let mut query = input.query.trim().to_owned();
	if query.chars().count() > 100 {
		query.clear();
	}
	let alt = if photo.alt.is_empty() {
		query.clone()
	} else {
		photo.alt.clone()
	};
	if !photo.hotlink.starts_with("https://images.unsplash.com/")
		|| photo.width < 1
		|| photo.height < 1
	{
		return fail("store stock photo", "unsupported or oversized image");
	}
	let (width, height) = if photo.width > 2400 {
		(
			2400,
			(photo.height.saturating_mul(2400) / photo.width).max(1),
		)
	} else {
		(photo.width, photo.height)
	};
	let source = AssetSource {
		kind: "stock".into(),
		provider: photo.provider.clone(),
		provider_id: photo.id.clone(),
		photographer: photo.photographer,
		photographer_url: photo.photographer_url,
		page_url: photo.page_url,
		license: photo.license,
		query,
	};
	let asset = Asset {
		id: hex::encode(Sha256::digest(
			format!("{}:{}", photo.provider, photo.id).as_bytes(),
		)),
		key: String::new(),
		mime_type: "image/jpeg",
		byte_size: 0,
		width: width as i32,
		height: height as i32,
		source,
		url: photo.hotlink,
	};
	record(&state, &id, asset, &alt).await
}
async fn upload(
	State(state): State<ApiState>,
	Path(id): Path<String>,
	headers: HeaderMap,
	body: Body,
) -> Response {
	if let Err(response) = owned(&state, &id, &headers).await {
		return response;
	}
	static UPLOADS: OnceLock<Semaphore> = OnceLock::new();
	let _slot = UPLOADS
		.get_or_init(|| Semaphore::new(4))
		.acquire()
		.await
		.expect("upload semaphore remains open");
	let mut request = Request::new(body);
	*request.headers_mut() = headers;
	let data = match uploaded(request, &state).await {
		Ok(data) => data,
		Err(()) => {
			return error(
				StatusCode::BAD_REQUEST,
				"Choose an image of at most 15 MB to upload",
			);
		}
	};
	let image = match normalize::normalize(data).await {
		Ok(image) => image,
		Err(normalize::Error::Unsupported) => {
			return error(StatusCode::UNPROCESSABLE_ENTITY, UPLOAD_ERROR);
		}
		Err(error) => return fail("store uploaded photo", error),
	};
	let digest = hex::encode(Sha256::digest(&image.bytes));
	let extension = if image.mime == "image/png" {
		"png"
	} else {
		"jpg"
	};
	let key = format!("presentations/{id}/assets/{digest}.{extension}");
	let store = state.objects.as_ref().expect("owned checks storage");
	if let Err(error) = store
		.put_immutable(
			&key,
			&image.bytes,
			image.bytes.len() as i64,
			image.mime,
			&digest,
		)
		.await
	{
		return fail("store uploaded photo", error);
	}
	let asset = Asset {
		id: digest,
		key,
		mime_type: image.mime,
		byte_size: image.bytes.len() as i32,
		width: image.width as i32,
		height: image.height as i32,
		source: AssetSource {
			kind: "upload".into(),
			..Default::default()
		},
		url: String::new(),
	};
	record(&state, &id, asset, "").await
}
async fn uploaded(request: Request<Body>, state: &ApiState) -> Result<Vec<u8>, ()> {
	let mut multipart = Multipart::from_request(request, state)
		.await
		.map_err(|_| ())?;
	while let Some(mut field) = multipart.next_field().await.map_err(|_| ())? {
		if field.name() != Some("file") {
			continue;
		}
		let mut data = Vec::new();
		while let Some(chunk) = field.chunk().await.map_err(|_| ())? {
			if data.len() + chunk.len() > MAX_SOURCE {
				return Err(());
			}
			data.extend_from_slice(&chunk);
		}
		return Ok(data);
	}
	Err(())
}
