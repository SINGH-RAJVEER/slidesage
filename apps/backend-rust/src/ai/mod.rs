//! Native BYOK connection management and provider model discovery.
mod catalog_sort;
pub mod credentials;
pub mod provider;

use crate::http::ApiState;
use axum::{
	Router,
	extract::{Path, Request, State},
	http::{HeaderMap, StatusCode},
	response::{IntoResponse, Response},
	routing::{get, post, put},
};
use chrono::NaiveDateTime;
use credentials::Credential;
use provider::{Catalog, Model};
use serde::{
	Deserialize, Serialize,
	de::{MapAccess, Visitor},
};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use std::{collections::HashSet, sync::Arc};

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("AI provider request failed")]
	Request,
	#[error("provider connections require more than 50 points")]
	Points,
	#[error("The provider rejected this API key.")]
	Rejected,
	#[error("This account has no compatible text-generation models.")]
	Incompatible,
	#[error("{0}")]
	Unavailable(&'static str),
	#[error(transparent)]
	Database(#[from] sqlx::Error),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Selection {
	pub provider: String,
	pub model: String,
}

#[derive(Debug, FromRow)]
struct Connection {
	provider: String,
	encrypted_api_key: String,
	encryption_iv: String,
	encryption_key_version: i32,
	key_last_four: String,
	status: String,
	enabled: bool,
	validated_at: NaiveDateTime,
	last_used_at: Option<NaiveDateTime>,
}
impl Connection {
	fn credential(&self) -> Credential {
		Credential {
			encrypted_api_key: self.encrypted_api_key.clone(),
			encryption_iv: self.encryption_iv.clone(),
			encryption_key_version: self.encryption_key_version,
			key_last_four: self.key_last_four.clone(),
		}
	}
	fn summary(&self) -> Value {
		let mut result = json!({"provider": self.provider, "status": self.status, "enabled": self.enabled, "keyHint": format!("....{}", self.key_last_four), "validatedAt": timestamp(self.validated_at)});
		if let Some(last) = self.last_used_at {
			result["lastUsedAt"] = json!(timestamp(last));
		}
		result
	}
}
fn timestamp(value: NaiveDateTime) -> String {
	value.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[derive(Clone)]
pub struct Service {
	database: PgPool,
	catalog: Catalog,
}
impl Service {
	pub fn new(database: PgPool) -> Self {
		Self {
			database,
			catalog: Catalog::default(),
		}
	}
	pub fn with_provider_endpoints(mut self, endpoints: [String; 3]) -> Self {
		self.catalog = self.catalog.with_endpoints(endpoints);
		self
	}
	async fn eligibility(&self, user: &str) -> Result<i64, Error> {
		let balance = sqlx::query_scalar!("SELECT balance_millis FROM users WHERE id = $1", user)
			.fetch_one(&self.database)
			.await?;
		if balance <= 50000 {
			return Err(Error::Points);
		}
		Ok(balance)
	}
	pub async fn get_selection(&self, user: &str) -> Result<Option<Selection>, Error> {
		let row = sqlx::query!(
			"SELECT selected_provider, selected_model FROM user_ai_preferences WHERE user_id = $1",
			user
		)
		.fetch_optional(&self.database)
		.await?;
		row.map(|row| {
			Ok(Selection {
				provider: row.selected_provider.ok_or(Error::Request)?,
				model: row.selected_model.ok_or(Error::Request)?,
			})
		})
		.transpose()
	}
	async fn set_selection(&self, user: &str, selection: &Selection) -> Result<(), Error> {
		if !valid_provider(&selection.provider)
			|| provider::normalize_model(&selection.model).is_none()
		{
			return Err(Error::Request);
		}
		sqlx::query!("INSERT INTO user_ai_preferences (user_id, selected_provider, selected_model) VALUES ($1, $2, $3) ON CONFLICT (user_id) DO UPDATE SET selected_provider = EXCLUDED.selected_provider, selected_model = EXCLUDED.selected_model, updated_at = NOW()", user, selection.provider, selection.model).execute(&self.database).await?;
		Ok(())
	}
	async fn connection(&self, user: &str, provider: &str) -> Result<Connection, Error> {
		Ok(sqlx::query_as!(Connection, "SELECT provider, encrypted_api_key, encryption_iv, encryption_key_version, key_last_four, status, enabled, validated_at, last_used_at FROM ai_provider_connections WHERE user_id = $1 AND provider = $2", user, provider).fetch_one(&self.database).await?)
	}
	pub async fn mark_invalid(&self, user: &str, provider: &str) -> Result<(), Error> {
		sqlx::query!("UPDATE ai_provider_connections SET status = 'invalid', updated_at = NOW() WHERE user_id = $1 AND provider = $2", user, provider).execute(&self.database).await?;
		Ok(())
	}
	pub async fn mark_used(&self, user: &str, provider: &str) -> Result<(), Error> {
		sqlx::query!("UPDATE ai_provider_connections SET last_used_at = NOW(), updated_at = NOW() WHERE user_id = $1 AND provider = $2", user, provider).execute(&self.database).await?;
		Ok(())
	}
	pub async fn credential_for_generation(
		&self,
		user: &str,
		requested: Option<Selection>,
	) -> Result<Option<(Selection, String)>, Error> {
		let Some(selected) = (match requested {
			Some(value) => Some(value),
			None => self.get_selection(user).await?,
		}) else {
			return Ok(None);
		};
		if !valid_provider(&selected.provider)
			|| provider::normalize_model(&selected.model).is_none()
		{
			return Err(Error::Request);
		}
		let connection = self.connection(user, &selected.provider).await?;
		if connection.status != "valid" || !connection.enabled {
			return Ok(None);
		}
		let key = credentials::decrypt(user, &selected.provider, &connection.credential())?;
		Ok(Some((selected, key)))
	}
	async fn resolve(&self, user: &str, selected: &Selection) -> Result<String, Error> {
		let connection = self.connection(user, &selected.provider).await?;
		if connection.status != "valid" {
			return Err(Error::Request);
		}
		let key = credentials::decrypt(user, &selected.provider, &connection.credential())?;
		let models = match self.catalog.validate(&selected.provider, &key).await {
			Ok(models) => models,
			Err(error) => {
				if matches!(error, Error::Rejected | Error::Incompatible) {
					let _ = self.mark_invalid(user, &selected.provider).await;
				}
				return Err(error);
			}
		};
		if !models.iter().any(|model| model.model == selected.model) {
			return Err(Error::Request);
		}
		Ok(key)
	}
}

#[derive(Clone)]
struct StateData {
	api: ApiState,
	service: Service,
}
pub fn router(state: ApiState) -> Router {
	let service = Service::new(state.database.clone());
	router_with_service(state, service)
}
pub fn router_with_service(state: ApiState, service: Service) -> Router {
	Router::new()
		.route("/ai/config", get(config))
		.route("/ai/connections", post(create))
		.route("/ai/connections/{provider}", put(update).delete(delete))
		.route("/ai/connections/{provider}/enabled", put(enabled))
		.route("/ai/selection", put(select))
		.with_state(Arc::new(StateData {
			api: state,
			service,
		}))
}
fn identity(state: &StateData, headers: &HeaderMap) -> Result<String, Response> {
	state
		.api
		.auth
		.user_id(headers)
		.ok_or_else(|| error_response(StatusCode::UNAUTHORIZED, "Unauthorized", None))
}

async fn config(State(state): State<Arc<StateData>>, headers: HeaderMap) -> Response {
	let user = match identity(&state, &headers) {
		Ok(user) => user,
		Err(response) => return response,
	};
	match config_result(&state.service, &user).await {
		Ok(result) => response(StatusCode::OK, result),
		Err(error) => failure(error),
	}
}
async fn config_result(service: &Service, user: &str) -> Result<Value, Error> {
	let connections = sqlx::query_as!(Connection, "SELECT provider, encrypted_api_key, encryption_iv, encryption_key_version, key_last_four, status, enabled, validated_at, last_used_at FROM ai_provider_connections WHERE user_id = $1", user).fetch_all(&service.database).await?;
	let mut jobs = tokio::task::JoinSet::new();
	for (index, mut connection) in connections.into_iter().enumerate() {
		let service = service.clone();
		let user = user.to_owned();
		jobs.spawn(async move {
			let mut error_text = None;
			let mut models = Vec::new();
			if connection.status == "valid" {
				let result = match credentials::decrypt(
					&user,
					&connection.provider,
					&connection.credential(),
				) {
					Ok(key) => service.catalog.discover(&connection.provider, &key).await,
					Err(error) => Err(error),
				};
				match result {
					Ok(catalog) => models = catalog,
					Err(error) => {
						error_text = Some(match error {
							Error::Rejected => {
								"The provider rejected this API key. Replace it to refresh models."
							}
							Error::Incompatible => {
								"The provider no longer lists a compatible generation model."
							}
							_ => "The provider model list is temporarily unavailable.",
						});
						if matches!(error, Error::Rejected | Error::Incompatible) {
							connection.status = "invalid".into();
							let _ = service.mark_invalid(&user, &connection.provider).await;
						}
					}
				}
			}
			(index, connection, models, error_text)
		});
	}
	let mut results = Vec::new();
	while let Some(result) = jobs.join_next().await {
		results.push(result.map_err(|_| Error::Request)?);
	}
	results.sort_by_key(|result| result.0);
	let mut models: Vec<Model> = Vec::new();
	let mut summaries = Vec::new();
	let mut valid = HashSet::new();
	let mut enabled = HashSet::new();
	let mut errors = serde_json::Map::new();
	for (_, connection, catalog, error) in results {
		if connection.status == "valid" {
			valid.insert(connection.provider.clone());
			if connection.enabled {
				enabled.insert(connection.provider.clone());
			}
		}
		if let Some(error) = error {
			errors.insert(connection.provider.clone(), json!(error));
		}
		summaries.push(connection.summary());
		models.extend(catalog);
	}
	let stored = service.get_selection(user).await?;
	let selected = stored.clone().or_else(|| {
		models
			.iter()
			.find(|model| model.recommended)
			.or_else(|| models.first())
			.map(|model| Selection {
				provider: model.provider.clone(),
				model: model.model.clone(),
			})
	});
	let balance = sqlx::query_scalar!("SELECT balance_millis FROM users WHERE id = $1", user)
		.fetch_one(&service.database)
		.await?;
	let byok = selected.as_ref().is_some_and(|selection| {
		valid.contains(&selection.provider) && enabled.contains(&selection.provider)
	});
	let selection = if byok { selected.clone() } else { stored };
	let generation = if byok {
		json!({"mode": "byok", "model": selected.map(|selection| selection.model), "billing": "provider"})
	} else {
		json!({"mode": "openrouter", "model": null, "billing": "points"})
	};
	let mut result = json!({"generation": generation, "eligibility": {"eligible": balance > 50000, "slideTokens": balance as f64 / 1000.0, "minimumPointsExclusive": 50}, "connections": summaries, "models": models, "selection": selection});
	if !errors.is_empty() {
		result["modelCatalogErrors"] = Value::Object(errors);
	}
	Ok(result)
}

async fn create(
	State(state): State<Arc<StateData>>,
	headers: HeaderMap,
	request: Request,
) -> Response {
	upsert(state, headers, request, None).await
}
async fn update(
	State(state): State<Arc<StateData>>,
	Path(provider): Path<String>,
	headers: HeaderMap,
	request: Request,
) -> Response {
	upsert(state, headers, request, Some(provider)).await
}
async fn upsert(
	state: Arc<StateData>,
	headers: HeaderMap,
	request: Request,
	path: Option<String>,
) -> Response {
	let user = match identity(&state, &headers) {
		Ok(user) => user,
		Err(response) => return response,
	};
	let input = match decode::<0>(request).await {
		Ok(input) => input,
		Err(response) => return response,
	};
	let create = path.is_none();
	let provider = path.unwrap_or(input.provider);
	if !valid_provider(&provider) || input.key.is_empty() {
		return error_response(
			StatusCode::BAD_REQUEST,
			"Provider and API key are required",
			None,
		);
	}
	let result = async {
		let key = input.key.trim();
		if key.len() < 8 || key.len() > 512 || key.contains(['\r', '\n', '\0']) { return Err(Error::Request); }
		state.service.eligibility(&user).await?;
		let models = state.service.catalog.validate(&provider, key).await?;
		let credential = credentials::encrypt(&user, &provider, key)?;
		let connection = sqlx::query_as!(Connection, "INSERT INTO ai_provider_connections (id, user_id, provider, encrypted_api_key, encryption_iv, encryption_key_version, key_last_four, status, validated_at) VALUES (md5(random()::text || clock_timestamp()::text), $1, $2, $3, $4, $5, $6, 'valid', NOW()) ON CONFLICT (user_id, provider) DO UPDATE SET encrypted_api_key = EXCLUDED.encrypted_api_key, encryption_iv = EXCLUDED.encryption_iv, encryption_key_version = EXCLUDED.encryption_key_version, key_last_four = EXCLUDED.key_last_four, status = 'valid', enabled = true, validated_at = NOW(), updated_at = NOW() RETURNING provider, encrypted_api_key, encryption_iv, encryption_key_version, key_last_four, status, enabled, validated_at, last_used_at", user, provider, credential.encrypted_api_key, credential.encryption_iv, credential.encryption_key_version, credential.key_last_four).fetch_one(&state.service.database).await?;
		if state.service.get_selection(&user).await?.is_none() { if let Some(model) = models.first() { state.service.set_selection(&user, &Selection { provider: model.provider.clone(), model: model.model.clone() }).await?; } }
		Ok(json!({"connection": connection.summary(), "availableModels": models}))
	}.await;
	match result {
		Ok(value) => response(
			if create {
				StatusCode::CREATED
			} else {
				StatusCode::OK
			},
			value,
		),
		Err(error) => failure(error),
	}
}
async fn delete(
	State(state): State<Arc<StateData>>,
	Path(provider): Path<String>,
	headers: HeaderMap,
) -> Response {
	let user = match identity(&state, &headers) {
		Ok(user) => user,
		Err(response) => return response,
	};
	if !valid_provider(&provider) {
		return error_response(StatusCode::BAD_REQUEST, "Invalid provider", None);
	}
	let result: Result<(), Error> = async {
		let mut transaction = state.service.database.begin().await?;
		sqlx::query!(
			"DELETE FROM ai_provider_connections WHERE user_id = $1 AND provider = $2",
			user,
			provider
		)
		.execute(&mut *transaction)
		.await?;
		sqlx::query!(
			"DELETE FROM user_ai_preferences WHERE user_id = $1 AND selected_provider = $2",
			user,
			provider
		)
		.execute(&mut *transaction)
		.await?;
		transaction.commit().await?;
		Ok(())
	}
	.await;
	match result {
		Ok(()) => StatusCode::NO_CONTENT.into_response(),
		Err(error) => failure(error),
	}
}
async fn enabled(
	State(state): State<Arc<StateData>>,
	Path(provider): Path<String>,
	headers: HeaderMap,
	request: Request,
) -> Response {
	let user = match identity(&state, &headers) {
		Ok(user) => user,
		Err(response) => return response,
	};
	if !valid_provider(&provider) {
		return error_response(StatusCode::BAD_REQUEST, "Invalid provider", None);
	}
	let input = match decode::<1>(request).await {
		Ok(input) => input,
		Err(response) => return response,
	};
	match sqlx::query!("UPDATE ai_provider_connections SET enabled = $3, updated_at = NOW() WHERE user_id = $1 AND provider = $2", user, provider, input.enabled).execute(&state.service.database).await {
		Ok(result) if result.rows_affected() > 0 => response(StatusCode::OK, json!({"provider": provider, "enabled": input.enabled})),
		_ => failure(Error::Request),
	}
}
async fn select(
	State(state): State<Arc<StateData>>,
	headers: HeaderMap,
	request: Request,
) -> Response {
	let user = match identity(&state, &headers) {
		Ok(user) => user,
		Err(response) => return response,
	};
	let input = match decode::<2>(request).await {
		Ok(input) => input,
		Err(response) => return response,
	};
	if !valid_provider(&input.provider) || input.model.trim().is_empty() {
		return error_response(
			StatusCode::BAD_REQUEST,
			"Provider and model are required",
			None,
		);
	}
	let selected = Selection {
		provider: input.provider,
		model: input.model,
	};
	let result = async {
		state.service.eligibility(&user).await?;
		state.service.resolve(&user, &selected).await?;
		state.service.set_selection(&user, &selected).await
	}
	.await;
	match result {
		Ok(()) => response(StatusCode::OK, json!({"selection": selected})),
		Err(error) => failure(error),
	}
}
fn valid_provider(provider: &str) -> bool {
	provider::provider_index(provider).is_some()
}
fn response(status: StatusCode, value: Value) -> Response {
	(
		status,
		[("content-type", "application/json; charset=utf-8")],
		format!("{value}\n"),
	)
		.into_response()
}
fn error_response(status: StatusCode, message: &str, code: Option<&str>) -> Response {
	let mut value = json!({"error": {"message": message}});
	if let Some(code) = code {
		value["error"]["code"] = json!(code);
	}
	response(status, value)
}
fn failure(error: Error) -> Response {
	match error {
		Error::Rejected => error_response(
			StatusCode::FORBIDDEN,
			"The provider rejected this API key.",
			Some("PROVIDER_KEY_REJECTED"),
		),
		Error::Incompatible => error_response(
			StatusCode::UNPROCESSABLE_ENTITY,
			"This account has no compatible text-generation models.",
			Some("PROVIDER_NO_COMPATIBLE_MODELS"),
		),
		Error::Unavailable(message) => error_response(
			StatusCode::BAD_GATEWAY,
			message,
			Some("PROVIDER_VALIDATION_UNAVAILABLE"),
		),
		Error::Points => response(
			StatusCode::FORBIDDEN,
			json!({"error": {"message": "provider connections require more than 50 points", "code": "BYOK_POINTS_REQUIRED"}, "minimum_points_exclusive": 50}),
		),
		_ => error_response(StatusCode::BAD_REQUEST, "AI provider request failed", None),
	}
}

#[derive(Default)]
struct Input<const KIND: u8> {
	provider: String,
	key: String,
	model: String,
	enabled: bool,
}
impl<'de, const KIND: u8> Deserialize<'de> for Input<KIND> {
	fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
		struct InputVisitor<const KIND: u8>;
		impl<'de, const KIND: u8> Visitor<'de> for InputVisitor<KIND> {
			type Value = Input<KIND>;
			fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
				formatter.write_str("a JSON object")
			}
			fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
				Ok(Input::default())
			}
			fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
				let mut input = Input::default();
				while let Some(field) = map.next_key::<String>()? {
					let field = fold_name(&field);
					match field.as_str() {
						"provider" if KIND == 0 || KIND == 2 => {
							if let Some(value) = map.next_value::<Option<String>>()? {
								input.provider = value;
							}
						}
						"apikey" if KIND == 0 => {
							if let Some(value) = map.next_value::<Option<String>>()? {
								input.key = value;
							}
						}
						"model" if KIND == 2 => {
							if let Some(value) = map.next_value::<Option<String>>()? {
								input.model = value;
							}
						}
						"enabled" if KIND == 1 => {
							if let Some(value) = map.next_value::<Option<bool>>()? {
								input.enabled = value;
							}
						}
						_ => return Err(serde::de::Error::custom("unknown field")),
					}
				}
				Ok(input)
			}
		}
		decoder.deserialize_any(InputVisitor::<KIND>)
	}
}
async fn decode<const KIND: u8>(request: Request) -> Result<Input<KIND>, Response> {
	crate::http::json::decode(request.into_body(), 16 * 1024)
		.await
		.map_err(|error| match error {
			crate::http::json::ReadError::TooLarge => error_response(
				StatusCode::PAYLOAD_TOO_LARGE,
				"Request body is too large",
				None,
			),
			_ => error_response(StatusCode::BAD_REQUEST, "Invalid request body", None),
		})
}

fn fold_name(value: &str) -> String {
	value
		.chars()
		.map(|character| match character {
			'\u{17f}' => 's',
			'\u{212a}' => 'k',
			_ => character.to_ascii_lowercase(),
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn input_preserves_go_duplicate_null_case_and_unknown_field_rules() {
		let input: Input<0> =
			serde_json::from_str(r#"{"PROVIDER":"openai","apiKey":"first-key","apiKey":null}"#)
				.unwrap();
		assert_eq!(input.provider, "openai");
		assert_eq!(input.key, "first-key");
		assert!(serde_json::from_str::<Input<0>>(r#"{"enabled":true}"#).is_err());
		assert!(serde_json::from_str::<Input<1>>(r#"{"enabled":1}"#).is_err());
		let input: Input<1> = serde_json::from_str(r#"{"enabled":true,"ENABLED":null}"#).unwrap();
		assert!(input.enabled);
		assert!(
			serde_json::from_str::<Input<2>>("null")
				.unwrap()
				.model
				.is_empty()
		);
	}
}
