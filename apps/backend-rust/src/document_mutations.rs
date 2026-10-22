//! Transactional document saves and template creation through the private converter.
use std::collections::BTreeMap;

use axum::{
	Router,
	body::{Body, to_bytes},
	extract::{Path, State},
	http::{HeaderMap, StatusCode},
	response::Response,
	routing::{post, put},
};
use serde::{
	Deserialize, Deserializer, Serialize,
	de::{MapAccess, Visitor},
};
use serde_json::{json, value::RawValue};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};

use crate::{
	card_documents::{referenced_assets, response, revision_timestamp},
	converter_client::{Converter, Template},
	http::ApiState,
};

const MAX_DOCUMENT: usize = 2 << 20;

pub fn router(state: ApiState) -> Router {
	Router::new()
		.route("/presentations/{id}/document", put(save))
		.route(
			"/templates/{templateId}/presentations",
			post(create_template),
		)
		.route(
			"/presentations/{id}/templates/{templateId}",
			post(prepare_template),
		)
		.with_state(state)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Revision {
	revision: i32,
	sha256: String,
	byte_size: i64,
	card_count: i32,
	schema_version: i32,
	operation_kind: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	base_revision: Option<i32>,
	created_at: String,
	#[serde(skip)]
	document: Box<RawValue>,
}

struct Prepared {
	document: Box<RawValue>,
	sha256: String,
	card_count: i32,
	assets: Vec<String>,
}

enum CommitError {
	Conflict,
	UnknownAsset,
	Database(sqlx::Error),
}
impl From<sqlx::Error> for CommitError {
	fn from(value: sqlx::Error) -> Self {
		Self::Database(value)
	}
}

fn fail(message: &str, detail: impl std::fmt::Debug) -> Response {
	eprintln!("{message}: {detail:?}");
	error(
		StatusCode::INTERNAL_SERVER_ERROR,
		"Unable to load the presentation",
	)
}
fn error(status: StatusCode, message: &str) -> Response {
	response(status, json!({"error":{"message":message}}))
}
fn operation_valid(id: &str) -> bool {
	(16..=128).contains(&id.len())
		&& id
			.bytes()
			.all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

// Struct fields are decoded in order, case-insensitively, including duplicates.
struct Fields(Vec<(String, Box<RawValue>)>);
impl<'de> Deserialize<'de> for Fields {
	fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
		struct Object;
		impl<'de> Visitor<'de> for Object {
			type Value = Fields;
			fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
				f.write_str("object")
			}
			fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Fields, M::Error> {
				let mut fields = Vec::new();
				while let Some(value) = map.next_entry()? {
					fields.push(value);
				}
				Ok(Fields(fields))
			}
		}
		decoder.deserialize_map(Object)
	}
}
fn fields(text: &str) -> Result<Vec<(String, Box<RawValue>)>, ()> {
	if text.trim() == "null" {
		return Ok(Vec::new());
	}
	serde_json::from_str::<Fields>(text)
		.map(|value| value.0)
		.map_err(|_| ())
}
fn key_matches(key: &str, target: &str) -> bool {
	key.replace('ſ', "s")
		.replace('K', "k")
		.eq_ignore_ascii_case(target)
}
fn string_field(raw: &str, current: &mut String) -> Result<(), ()> {
	if raw != "null" {
		*current = serde_json::from_str(&crate::http::json::replace_lone_surrogates(raw))
			.map_err(|_| ())?;
	}
	Ok(())
}

async fn save(
	State(state): State<ApiState>,
	Path(id): Path<String>,
	headers: HeaderMap,
	body: Body,
) -> Response {
	let Some(user) = state
		.auth
		.user_id(&headers)
		.filter(|user| !user.trim().is_empty())
	else {
		return error(StatusCode::UNAUTHORIZED, "Authentication required");
	};
	let Some(converter) = state.converter.as_ref() else {
		return error(StatusCode::SERVICE_UNAVAILABLE, "Editing is not available");
	};
	let raw = match to_bytes(body, MAX_DOCUMENT + (32 << 10)).await {
		Ok(raw) => raw,
		Err(_) => {
			return error(
				StatusCode::PAYLOAD_TOO_LARGE,
				"The presentation is too large to save",
			);
		}
	};
	let text = String::from_utf8_lossy(&raw);
	let mut base = 0_i64;
	let mut operation = String::new();
	let mut document = None;
	let decoded = fields(&text).and_then(|fields| {
		for (key, value) in fields {
			if key_matches(&key, "baseRevision") && value.get() != "null" {
				base = serde_json::from_str(value.get()).map_err(|_| ())?;
			} else if key_matches(&key, "operationId") {
				string_field(value.get(), &mut operation)?;
			} else if key_matches(&key, "document") {
				document = Some(value);
			}
		}
		Ok(())
	});
	if decoded.is_err() || base < 1 || !operation_valid(&operation) || document.is_none() {
		return error(
			StatusCode::BAD_REQUEST,
			"Request must name a base revision, an operation ID, and a document",
		);
	}
	if let Err(response) = editable(&state, &id, &user).await {
		return response;
	}
	let ids = match sqlx::query_scalar!(
		"SELECT sha256::text AS \"sha256!\" FROM card_assets WHERE presentation_id = $1 ORDER BY sha256",
		id
	)
	.fetch_all(&state.database)
	.await
	{
		Ok(ids) => ids,
		Err(error) => return fail("list presentation assets", error),
	};
	let validated = match converter.validate(&document.unwrap(), &ids).await {
		Ok(value) => value,
		Err(error) => return fail("validate edited document", error),
	};
	if let Some(issue) = validated.issue {
		return response(
			StatusCode::UNPROCESSABLE_ENTITY,
			json!({"error":{"message": format!("The presentation is not valid: {}: {}", issue.path, issue.message)}, "issue": issue}),
		);
	}
	let Some(document) = validated.document else {
		return fail("validate edited document", "missing document");
	};
	let prepared = match prepare(document) {
		Ok(value) => value,
		Err(message) => {
			return error(
				StatusCode::UNPROCESSABLE_ENTITY,
				&format!("The presentation cannot be stored: {message}"),
			);
		}
	};
	let title = title(&prepared.document);
	let mut tx = match state.database.begin().await {
		Ok(tx) => tx,
		Err(error) => return fail("begin save", error),
	};
	let (revision, duplicate) = match commit(
		&mut tx,
		CommitInput {
			id: &id,
			user: &user,
			operation: &operation,
			kind: "manual_edit",
			expected: base,
			prepared,
			provenance: r#"{"source":"editor"}"#,
		},
	)
	.await
	{
		Ok(value) => value,
		Err(CommitError::Conflict) => {
			let current = sqlx::query_scalar!(
				"SELECT current_card_revision FROM presentations WHERE id=$1 AND user_id=$2",
				id,
				user
			)
			.fetch_optional(&state.database)
			.await
			.ok()
			.flatten()
			.flatten()
			.unwrap_or(0);
			return response(
				StatusCode::CONFLICT,
				json!({"error":{"message":"This presentation was changed elsewhere. Reload it before editing."},"currentRevision":current}),
			);
		}
		Err(CommitError::UnknownAsset) => {
			return error(
				StatusCode::UNPROCESSABLE_ENTITY,
				"The presentation shows an image it does not have",
			);
		}
		Err(CommitError::Database(error)) => return fail("commit edited document", error),
	};
	if !duplicate {
		let summary = json!({"title":title,"totalSlides":revision.card_count,"currentRevision":{"revision":revision.revision,"cardCount":revision.card_count}}).to_string();
		if let Err(error) = sqlx::query!("UPDATE presentations SET title=$1, slides_data=slides_data || $2::text::jsonb, revision=revision+1, updated_at=NOW() WHERE id=$3", title, summary, id).execute(&mut *tx).await { return fail("update presentation summary", error); }
	}
	if let Err(error) = tx.commit().await {
		return fail("commit save", error);
	}
	#[derive(Serialize)]
	struct Output<'a> {
		revision: &'a Revision,
		document: &'a RawValue,
	}
	response(
		StatusCode::OK,
		Output {
			revision: &revision,
			document: &revision.document,
		},
	)
}

async fn editable(state: &ApiState, id: &str, user: &str) -> Result<(), Response> {
	let status = sqlx::query_scalar!("SELECT COALESCE(slides_data->>'status', '') AS \"status!\" FROM presentations WHERE id=$1 AND user_id=$2", id, user).fetch_optional(&state.database).await;
	match status {
		Ok(Some(status)) if status == "ready" => Ok(()),
		Ok(Some(_)) => Err(error(
			StatusCode::CONFLICT,
			"This presentation cannot be edited while it is generating or failed",
		)),
		_ => Err(error(StatusCode::NOT_FOUND, "Presentation not found")),
	}
}

fn title(document: &RawValue) -> String {
	let mut title = String::new();
	if let Ok(fields) = fields(document.get()) {
		for (key, value) in fields {
			if key_matches(&key, "title") {
				let _ = string_field(value.get(), &mut title);
			}
		}
	}
	title
}

fn prepare(document: Box<RawValue>) -> Result<Prepared, String> {
	let compact = compact(document.get());
	if compact.len() > MAX_DOCUMENT {
		return Err(format!(
			"invalid card document: document is {} bytes",
			compact.len()
		));
	}
	validate_jsonb(&compact)
		.map_err(|error| format!("invalid card document: document: {error}"))?;
	#[derive(Deserialize)]
	#[serde(rename_all = "camelCase")]
	struct Shape {
		schema_version: i32,
		card_order: Vec<String>,
		cards: Box<RawValue>,
	}
	let shape: Shape = serde_json::from_str(&compact)
		.map_err(|error| format!("invalid card document: {error}"))?;
	if shape.schema_version != 3
		|| shape.card_order.is_empty()
		|| shape.card_order.len() > 40
		|| !shape.cards.get().starts_with('{')
	{
		return Err(format!(
			"invalid card document: schema version {} with {} cards",
			shape.schema_version,
			shape.card_order.len()
		));
	}
	let assets = referenced_assets(&compact)
		.map_err(|_| "invalid card document: invalid image nodes".to_owned())?;
	Ok(Prepared {
		sha256: hex::encode(Sha256::digest(compact.as_bytes())),
		card_count: shape.card_order.len() as i32,
		assets,
		document: RawValue::from_string(compact).unwrap(),
	})
}
fn compact(raw: &str) -> String {
	let mut output = String::with_capacity(raw.len());
	let mut quoted = false;
	let mut escaped = false;
	for character in raw.chars() {
		if quoted || !matches!(character, ' ' | '\n' | '\r' | '\t') {
			output.push(character);
		}
		if escaped {
			escaped = false;
		} else if quoted && character == '\\' {
			escaped = true;
		} else if character == '"' {
			quoted = !quoted;
		}
	}
	output
}

struct CommitInput<'a> {
	id: &'a str,
	user: &'a str,
	operation: &'a str,
	kind: &'a str,
	expected: i64,
	prepared: Prepared,
	provenance: &'a str,
}

async fn commit(
	tx: &mut Transaction<'_, Postgres>,
	input: CommitInput<'_>,
) -> Result<(Revision, bool), CommitError> {
	let CommitInput {
		id,
		user,
		operation,
		kind,
		expected,
		prepared,
		provenance,
	} = input;
	let current = sqlx::query_scalar!("SELECT COALESCE(current_card_revision, 0) AS \"current!\" FROM presentations WHERE id=$1 FOR UPDATE", id).fetch_one(&mut **tx).await?;
	let previous = sqlx::query!("SELECT revision, sha256::text AS \"sha256!\", byte_size, card_count, schema_version, operation_kind::text AS \"operation_kind!\", base_revision, created_at, document::text AS \"document!\" FROM card_revisions WHERE presentation_id=$1 AND operation_id=$2", id, operation).fetch_optional(&mut **tx).await?;
	if let Some(previous) = previous {
		return Ok((
			Revision {
				revision: previous.revision,
				sha256: previous.sha256,
				byte_size: previous.byte_size,
				card_count: previous.card_count,
				schema_version: previous.schema_version,
				operation_kind: previous.operation_kind,
				base_revision: previous.base_revision,
				created_at: revision_timestamp(previous.created_at),
				document: RawValue::from_string(compact(&previous.document)).expect("stored JSONB"),
			},
			true,
		));
	}
	if i64::from(current) != expected {
		return Err(CommitError::Conflict);
	}
	if !prepared.assets.is_empty() {
		let found = sqlx::query_scalar!(
			"SELECT COUNT(*) AS \"count!\" FROM card_assets WHERE presentation_id=$1 AND sha256=ANY($2)",
			id,
			&prepared.assets
		)
		.fetch_one(&mut **tx)
		.await?;
		if found != prepared.assets.len() as i64 {
			return Err(CommitError::UnknownAsset);
		}
	}
	let number = sqlx::query_scalar!("SELECT COALESCE(MAX(revision),0)+1 AS \"revision!\" FROM card_revisions WHERE presentation_id=$1", id).fetch_one(&mut **tx).await?;
	let base = (expected > 0).then_some(current);
	let size = prepared.document.get().len() as i64;
	let body = prepared.document.get();
	let created = sqlx::query_scalar!("INSERT INTO card_revisions (presentation_id,revision,sha256,byte_size,card_count,schema_version,author_id,operation_kind,operation_id,base_revision,provenance,document) VALUES($1,$2,$3,$4,$5,3,$6,$7,$8,$9,$10::text::jsonb,$11::text::jsonb) RETURNING created_at", id, number, prepared.sha256, size, prepared.card_count, user, kind, operation, base, provenance, body).fetch_one(&mut **tx).await?;
	sqlx::query!(
		"UPDATE presentations SET current_card_revision=$1, updated_at=NOW() WHERE id=$2",
		number,
		id
	)
	.execute(&mut **tx)
	.await?;
	Ok((
		Revision {
			revision: number,
			sha256: prepared.sha256,
			byte_size: size,
			card_count: prepared.card_count,
			schema_version: 3,
			operation_kind: kind.to_owned(),
			base_revision: base,
			created_at: revision_timestamp(created),
			document: prepared.document,
		},
		false,
	))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TemplateAssetView {
	mime_type: &'static str,
	byte_size: i64,
	width: i32,
	height: i32,
	source: StringSource,
	url: String,
}
#[derive(Serialize)]
#[serde(transparent)]
struct StringSource(Box<RawValue>);

fn template_assets(deck: &Template) -> Result<BTreeMap<String, TemplateAssetView>, String> {
	let mut assets = BTreeMap::new();
	for (id, sample) in &deck.assets {
		if !sample.url.starts_with("https://images.unsplash.com/")
			|| sample.source.provider.is_empty()
			|| sample.source.provider_id.is_empty()
			|| sample.width < 1
			|| sample.height < 1
		{
			return Err(format!("invalid asset {id}"));
		}
		let digest = hex::encode(Sha256::digest(
			format!("{}:{}", sample.source.provider, sample.source.provider_id).as_bytes(),
		));
		if digest != *id {
			return Err(format!("invalid asset {id}"));
		}
		let (width, height) = if sample.width > 2400 {
			(
				2400,
				((i128::from(sample.height) * 2400 / i128::from(sample.width)).max(1)),
			)
		} else {
			(sample.width, i128::from(sample.height))
		};
		assets.insert(
			id.clone(),
			TemplateAssetView {
				mime_type: "image/jpeg",
				byte_size: 0,
				width: i32::try_from(width).map_err(|_| format!("invalid asset {id}"))?,
				height: i32::try_from(height).map_err(|_| format!("invalid asset {id}"))?,
				source: StringSource(
					RawValue::from_string(serde_json::to_string(&sample.source).unwrap()).unwrap(),
				),
				url: sample.url.clone(),
			},
		);
	}
	Ok(assets)
}
async fn load_template(
	converter: Option<&Converter>,
	template: &str,
) -> Result<(Template, BTreeMap<String, TemplateAssetView>), Response> {
	let Some(converter) = converter else {
		return Err(error(
			StatusCode::SERVICE_UNAVAILABLE,
			"Templates are not available",
		));
	};
	let deck = match converter.template(template).await {
		Ok(deck) => deck,
		Err(failure) if failure.status == 404 => {
			return Err(error(StatusCode::NOT_FOUND, "Template not found"));
		}
		Err(_) => {
			return Err(error(
				StatusCode::SERVICE_UNAVAILABLE,
				"The template could not be loaded. Try again shortly.",
			));
		}
	};
	let assets = template_assets(&deck).map_err(|error| fail("validate template asset", error))?;
	Ok((deck, assets))
}
async fn record_assets(
	tx: &mut Transaction<'_, Postgres>,
	id: &str,
	assets: &BTreeMap<String, TemplateAssetView>,
) -> Result<(), sqlx::Error> {
	for (digest, asset) in assets {
		let source = asset.source.0.get();
		sqlx::query!("INSERT INTO card_assets (presentation_id,sha256,object_key,mime_type,byte_size,width,height,source,remote_url) VALUES($1,$2,NULL,'image/jpeg',NULL,$3,$4,$5::text::jsonb,$6) ON CONFLICT(presentation_id,sha256) DO NOTHING",id,digest,asset.width,asset.height,source,asset.url).execute(&mut **tx).await?;
	}
	Ok(())
}
async fn prepare_template(
	State(state): State<ApiState>,
	Path((id, template)): Path<(String, String)>,
	headers: HeaderMap,
) -> Response {
	let Some(user) = state
		.auth
		.user_id(&headers)
		.filter(|user| !user.trim().is_empty())
	else {
		return error(StatusCode::UNAUTHORIZED, "Authentication required");
	};
	if state.objects.is_none() {
		return error(
			StatusCode::SERVICE_UNAVAILABLE,
			"Presentation storage is not configured",
		);
	}
	if let Err(response) = editable(&state, &id, &user).await {
		return response;
	}
	let (deck, assets) = match load_template(state.converter.as_deref(), &template).await {
		Ok(value) => value,
		Err(response) => return response,
	};
	let mut tx = match state.database.begin().await {
		Ok(tx) => tx,
		Err(error) => return fail("begin template assets", error),
	};
	if let Err(error) = record_assets(&mut tx, &id, &assets).await {
		return fail("register template assets", error);
	}
	if let Err(error) = tx.commit().await {
		return fail("register template assets", error);
	}
	#[derive(Serialize)]
	struct Output {
		document: Box<RawValue>,
		assets: BTreeMap<String, TemplateAssetView>,
	}
	response(
		StatusCode::OK,
		Output {
			document: deck.document,
			assets,
		},
	)
}
async fn create_template(
	State(state): State<ApiState>,
	Path(template): Path<String>,
	headers: HeaderMap,
	body: Body,
) -> Response {
	let Some(user) = state
		.auth
		.user_id(&headers)
		.filter(|user| !user.trim().is_empty())
	else {
		return error(StatusCode::UNAUTHORIZED, "Authentication required");
	};
	// Go's Decoder reads only the first value from a 4096-byte LimitReader.
	let raw = match read_prefix(body, 4096).await {
		Ok(raw) => raw,
		Err(()) => return error(StatusCode::BAD_REQUEST, "Request must name an operation ID"),
	};
	let mut operation = String::new();
	let decoded = (|| {
		let text = String::from_utf8_lossy(&raw);
		let mut decoder = serde_json::Deserializer::from_str(&text);
		let raw = Box::<RawValue>::deserialize(&mut decoder).map_err(|_| ())?;
		for (key, value) in fields(raw.get())? {
			if key_matches(&key, "operationId") {
				string_field(value.get(), &mut operation)?;
			}
		}
		Ok::<_, ()>(())
	})();
	if decoded.is_err() || !operation_valid(&operation) {
		return error(StatusCode::BAD_REQUEST, "Request must name an operation ID");
	}
	let id = uuid::Uuid::new_v5(
		&uuid::Uuid::NAMESPACE_OID,
		format!("{user}:{template}:{operation}").as_bytes(),
	)
	.to_string();
	let (deck, assets) = match load_template(state.converter.as_deref(), &template).await {
		Ok(value) => value,
		Err(response) => return response,
	};
	let title = title(&deck.document);
	let prepared = match prepare(deck.document) {
		Ok(value) => value,
		Err(error) => return fail("prepare starter presentation", error),
	};
	let summary=json!({"status":"ready","title":title,"totalSlides":prepared.card_count,"currentRevision":{"revision":1,"cardCount":prepared.card_count}}).to_string();
	let mut tx = match state.database.begin().await {
		Ok(tx) => tx,
		Err(error) => return fail("begin starter presentation", error),
	};
	if let Err(error)=sqlx::query!("INSERT INTO presentations(id,user_id,title,prompt,slides_data) VALUES($1,$2,$3,'',$4::text::jsonb) ON CONFLICT(id) DO NOTHING",id,user,title,summary).execute(&mut *tx).await {return fail("create starter presentation",error);}
	if let Err(error) = record_assets(&mut tx, &id, &assets).await {
		return fail("record starter images", error);
	}
	let provenance = json!({"source":"template","templateId":template}).to_string();
	if let Err(error) = commit(
		&mut tx,
		CommitInput {
			id: &id,
			user: &user,
			operation: &operation,
			kind: "generation",
			expected: 0,
			prepared,
			provenance: &provenance,
		},
	)
	.await
	{
		return match error {
			CommitError::Database(error) => fail("commit starter presentation", error),
			_ => fail("commit starter presentation", "revision conflict"),
		};
	}
	if let Err(error) = tx.commit().await {
		return fail("save starter presentation", error);
	}
	response(StatusCode::CREATED, json!({"presentationId":id}))
}
async fn read_prefix(mut body: Body, limit: usize) -> Result<Vec<u8>, ()> {
	use http_body_util::BodyExt;
	let mut raw = Vec::new();
	while raw.len() < limit {
		let Some(frame) = body.frame().await else {
			break;
		};
		let frame = frame.map_err(|_| ())?;
		if let Some(data) = frame.data_ref() {
			raw.extend_from_slice(&data[..data.len().min(limit - raw.len())]);
		}
	}
	Ok(raw)
}

fn validate_jsonb(text: &str) -> Result<(), String> {
	let bytes = text.as_bytes();
	let mut i = 0;
	while i < bytes.len() {
		if bytes[i] == b'"' {
			i += 1;
			while i < bytes.len() && bytes[i] != b'"' {
				if bytes[i] != b'\\' {
					i += 1;
					continue;
				}
				let start = i;
				i += 1;
				if bytes.get(i) != Some(&b'u') {
					i += 1;
					continue;
				}
				let code = u16::from_str_radix(&text[i + 1..i + 5], 16)
					.map_err(|_| "JSONB compatibility: invalid JSON".to_owned())?;
				i += 5;
				let reason = if code == 0 {
					Some("NUL Unicode escape is not supported")
				} else if (0xd800..=0xdbff).contains(&code) {
					let low = bytes
						.get(i..i + 6)
						.filter(|raw| raw.starts_with(b"\\u"))
						.and_then(|_| u16::from_str_radix(&text[i + 2..i + 6], 16).ok());
					if low.is_some_and(|low| (0xdc00..=0xdfff).contains(&low)) {
						i += 6;
						None
					} else {
						Some("unpaired high surrogate")
					}
				} else if (0xdc00..=0xdfff).contains(&code) {
					Some("unpaired low surrogate")
				} else {
					None
				};
				if let Some(reason) = reason {
					return Err(format!("JSONB compatibility at byte {start}: {reason}"));
				}
			}
		} else if bytes[i] == b'-' || bytes[i].is_ascii_digit() {
			let start = i;
			while i < bytes.len() && b"0123456789.eE+-".contains(&bytes[i]) {
				i += 1;
			}
			validate_number(&text[start..i])
				.map_err(|reason| format!("JSONB compatibility at byte {start}: {reason}"))?;
			continue;
		}
		i += 1;
	}
	Ok(())
}
fn validate_number(number: &str) -> Result<(), &'static str> {
	let number = number.strip_prefix('-').unwrap_or(number);
	let (mantissa, exponent) = if let Some(index) = number.find(['e', 'E']) {
		(
			&number[..index],
			number[index + 1..]
				.parse::<i64>()
				.map_err(|_| "number exponent exceeds PostgreSQL numeric limits")?,
		)
	} else {
		(number, 0)
	};
	if !(-1073741823..=1073741823).contains(&exponent) {
		return Err("number exponent exceeds PostgreSQL numeric limits");
	}
	let integer = mantissa.find('.').unwrap_or(mantissa.len());
	let scale = mantissa
		.find('.')
		.map_or(0, |index| mantissa.len() - index - 1);
	if scale as i64 - exponent > 16383 {
		return Err("number exceeds PostgreSQL numeric fractional scale limit of 16383");
	}
	let mut zeros = 0_i64;
	for digit in mantissa.bytes() {
		if digit == b'.' {
			continue;
		}
		if digit != b'0' {
			if integer as i64 - zeros + exponent > 131072 {
				return Err("number exceeds PostgreSQL numeric integer digit limit of 131072");
			}
			break;
		}
		zeros += 1;
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn jsonb_preserves_postgres_unicode_and_numeric_boundaries() {
		for raw in [
			r#"{"text":"literal\\u0000"}"#,
			r#"{"text":"\ud83d\ude00","n":1e131071}"#,
		] {
			assert!(validate_jsonb(raw).is_ok(), "{raw}");
		}
		for (raw, reason) in [
			(r#"{"text":"\u0000"}"#, "NUL Unicode"),
			(r#"{"text":"\ud800"}"#, "unpaired high"),
			(r#"{"text":"\udc00"}"#, "unpaired low"),
			("1e131072", "integer digit"),
			("1e-16384", "fractional scale"),
			("0e1073741824", "exponent"),
		] {
			assert!(validate_jsonb(raw).unwrap_err().contains(reason), "{raw}");
		}
	}
	#[test]
	fn compact_audit_body_keeps_numeric_lexemes_and_string_whitespace() {
		assert_eq!(
			compact("{ \"x\": 1e3, \"text\":\" a b \" }"),
			r#"{"x":1e3,"text":" a b "}"#
		);
	}
}
