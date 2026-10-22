//! Provider model catalog discovery and filtering.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::sync::Semaphore;

use super::Error;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Model {
	pub provider: String,
	pub model: String,
	pub label: String,
	pub description: String,
	#[serde(skip_serializing_if = "std::ops::Not::not")]
	pub recommended: bool,
}

#[derive(Clone)]
pub struct Catalog {
	client: reqwest::Client,
	endpoints: [String; 3],
	slots: Arc<[Semaphore; 3]>,
}

impl Default for Catalog {
	fn default() -> Self {
		Self {
			client: reqwest::Client::builder()
				.timeout(Duration::from_secs(15))
				.redirect(reqwest::redirect::Policy::limited(10))
				.build()
				.expect("provider HTTP client"),
			endpoints: [
				"https://api.openai.com/v1/models".into(),
				"https://generativelanguage.googleapis.com/v1beta/models".into(),
				"https://api.anthropic.com/v1/models".into(),
			],
			slots: Arc::new(std::array::from_fn(|_| Semaphore::new(1))),
		}
	}
}

impl Catalog {
	pub fn with_endpoints(mut self, endpoints: [String; 3]) -> Self {
		self.endpoints = endpoints;
		self
	}

	pub async fn discover(&self, provider: &str, key: &str) -> Result<Vec<Model>, Error> {
		let index = provider_index(provider).ok_or(Error::Request)?;
		let _slot = self.slots[index]
			.acquire()
			.await
			.map_err(|_| Error::Request)?;
		self.validate(provider, key).await
	}

	pub async fn validate(&self, provider: &str, key: &str) -> Result<Vec<Model>, Error> {
		let mut models = Vec::new();
		match provider {
			"openai" => {
				let value = self
					.request(
						&self.endpoints[0],
						[("Authorization", format!("Bearer {key}"))],
					)
					.await?;
				let mut data: Vec<OpenAIModel> = array(&value, "data")?;
				super::catalog_sort::sort(&mut data, |a, b| a.created > b.created);
				for item in data {
					if let Some(id) = normalize_model(&item.id).filter(|id| openai_text(id)) {
						models.push(descriptor(
							provider,
							&id,
							&id,
							"OpenAI text-generation model",
						));
					}
				}
			}
			"google" => {
				let mut token = String::new();
				for _ in 0..20 {
					let mut endpoint = format!("{}?pageSize=1000", self.endpoints[1]);
					if !token.is_empty() {
						endpoint.push_str(&format!("&pageToken={}", query_escape(&token)));
					}
					let value = self
						.request(&endpoint, [("x-goog-api-key", key.to_owned())])
						.await?;
					for item in array::<GoogleModel>(&value, "models")? {
						if item
							.supported_generation_methods
							.iter()
							.any(|method| method == "generateContent")
						{
							if let Some(id) = normalize_model(&item.base_model_id)
								.or_else(|| normalize_model(&item.name))
							{
								models.push(descriptor(
									provider,
									&id,
									&item.display_name,
									&item.description,
								));
							}
						}
					}
					token = field::<String>(&value, "nextPageToken")?;
					if models.len() >= 2000 || token.is_empty() {
						break;
					}
				}
			}
			"anthropic" => {
				let mut after = String::new();
				for _ in 0..20 {
					let mut endpoint = format!("{}?limit=1000", self.endpoints[2]);
					if !after.is_empty() {
						endpoint.push_str(&format!("&after_id={}", query_escape(&after)));
					}
					let value = self
						.request(
							&endpoint,
							[
								("x-api-key", key.to_owned()),
								("anthropic-version", "2023-06-01".to_owned()),
							],
						)
						.await?;
					for item in array::<AnthropicModel>(&value, "data")? {
						if item.capabilities.structured_outputs.supported {
							if let Some(id) = normalize_model(&item.id) {
								models.push(descriptor(
									provider,
									&id,
									&item.display_name,
									"Anthropic model with structured output support",
								));
							}
						}
					}
					after = field::<String>(&value, "last_id")?;
					if models.len() >= 2000
						|| !field::<bool>(&value, "has_more")?
						|| after.is_empty()
					{
						break;
					}
				}
			}
			_ => return Err(Error::Request),
		}
		let mut seen = HashSet::new();
		models.retain(|model| seen.insert(model.model.clone()));
		if let Some(first) = models.first_mut() {
			first.recommended = true;
		} else {
			return Err(Error::Incompatible);
		}
		Ok(models)
	}

	async fn request<const N: usize>(
		&self,
		endpoint: &str,
		headers: [(&str, String); N],
	) -> Result<Value, Error> {
		let mut request = self
			.client
			.get(endpoint)
			.header("Accept", "application/json");
		for (name, value) in headers {
			request = request.header(name, value);
		}
		let mut response = request.send().await.map_err(|_| {
			Error::Unavailable("The provider could not be reached. Try again shortly.")
		})?;
		match response.status().as_u16() {
			401 | 403 => return Err(Error::Rejected),
			200..=299 => (),
			_ => {
				return Err(Error::Unavailable(
					"The provider could not validate this API key.",
				));
			}
		}
		if response
			.content_length()
			.is_some_and(|length| length > 1 << 20)
		{
			return Err(invalid());
		}
		let mut bytes = Vec::new();
		while let Some(chunk) = response.chunk().await.map_err(|_| invalid())? {
			bytes.extend_from_slice(&chunk[..chunk.len().min((1 << 20) + 1 - bytes.len())]);
			if bytes.len() > 1 << 20 {
				break;
			}
		}
		let text = crate::http::json::replace_lone_surrogates(&go_utf8(&bytes));
		// encoding/json decodes the first value and ignores subsequent bytes.
		let mut decoder = serde_json::Deserializer::from_str(&text);
		let value = Value::deserialize(&mut decoder).map_err(|_| invalid())?;
		if value.is_null() {
			return Ok(Value::Object(Default::default()));
		}
		if !value.is_object() {
			return Err(invalid());
		}
		Ok(value)
	}
}

pub fn provider_index(provider: &str) -> Option<usize> {
	match provider {
		"openai" => Some(0),
		"google" => Some(1),
		"anthropic" => Some(2),
		_ => None,
	}
}
pub fn normalize_model(value: &str) -> Option<String> {
	let value = value.trim().strip_prefix("models/").unwrap_or(value.trim());
	(!value.is_empty() && value.len() <= 160 && !value.chars().any(char::is_control))
		.then(|| value.to_owned())
}
fn openai_text(id: &str) -> bool {
	let base = id
		.strip_prefix("ft:")
		.unwrap_or(id)
		.split(':')
		.next()
		.unwrap_or_default();
	let lower = base.to_lowercase();
	let bytes = base.as_bytes();
	let allowed = lower.starts_with("gpt-4o")
		|| lower.starts_with("gpt-4.1")
		|| (lower.starts_with("gpt-") && bytes.get(4).is_some_and(|b| (b'5'..=b'9').contains(b)))
		|| (bytes.len() > 1
			&& matches!(bytes[0], b'o' | b'O')
			&& (b'1'..=b'9').contains(&bytes[1]));
	allowed
		&& !["audio", "embedding", "moderation", "image"]
			.iter()
			.any(|word| id.to_lowercase().contains(word))
}
fn descriptor(provider: &str, id: &str, label: &str, description: &str) -> Model {
	let label = if label.trim().is_empty() { id } else { label };
	let description = if description.trim().is_empty() {
		format!("{provider} model")
	} else {
		description.to_owned()
	};
	Model {
		provider: provider.into(),
		model: id.into(),
		label: truncate(label, 160),
		description: truncate(&description, 500),
		recommended: false,
	}
}
fn truncate(value: &str, len: usize) -> String {
	go_utf8(&value.as_bytes()[..len.min(value.len())])
}
fn query_escape(value: &str) -> String {
	reqwest::Url::parse_with_params("http://unused", [("v", value)])
		.unwrap()
		.query()
		.unwrap()
		.strip_prefix("v=")
		.unwrap()
		.to_owned()
}
fn invalid() -> Error {
	Error::Unavailable("The provider returned an invalid model catalog.")
}
fn field<T: GoValue>(value: &Value, key: &str) -> Result<T, Error> {
	match value
		.as_object()
		.and_then(|object| {
			object
				.iter()
				.find(|(name, _)| super::fold_name(name) == super::fold_name(key))
		})
		.map(|(_, value)| value)
	{
		None | Some(Value::Null) => Ok(T::default()),
		Some(value) => T::parse(value),
	}
}
fn array<T: GoValue>(value: &Value, key: &str) -> Result<Vec<T>, Error> {
	field(value, key)
}
trait GoValue: Default {
	fn parse(value: &Value) -> Result<Self, Error>;
}
impl GoValue for String {
	fn parse(value: &Value) -> Result<Self, Error> {
		value.as_str().map(str::to_owned).ok_or_else(invalid)
	}
}
impl GoValue for i64 {
	fn parse(value: &Value) -> Result<Self, Error> {
		value.as_i64().ok_or_else(invalid)
	}
}
impl GoValue for bool {
	fn parse(value: &Value) -> Result<Self, Error> {
		value.as_bool().ok_or_else(invalid)
	}
}
impl<T: GoValue> GoValue for Vec<T> {
	fn parse(value: &Value) -> Result<Self, Error> {
		value
			.as_array()
			.ok_or_else(invalid)?
			.iter()
			.map(|value| {
				if value.is_null() {
					Ok(T::default())
				} else {
					T::parse(value)
				}
			})
			.collect()
	}
}
macro_rules! catalog_struct {
	($name:ident { $($field:ident: $kind:ty => $key:literal),* $(,)? }) => {
		#[derive(Default)] struct $name { $($field: $kind),* }
		impl GoValue for $name {
			fn parse(value: &Value) -> Result<Self, Error> {
				if value.is_null() { return Ok(Self::default()); }
				if !value.is_object() { return Err(invalid()); }
				Ok(Self { $($field: field(value, $key)?),* })
			}
		}
	};
}
catalog_struct!(OpenAIModel { id: String => "id", created: i64 => "created" });
catalog_struct!(GoogleModel { name: String => "name", base_model_id: String => "baseModelId", display_name: String => "displayName", description: String => "description", supported_generation_methods: Vec<String> => "supportedGenerationMethods" });
catalog_struct!(AnthropicModel { id: String => "id", display_name: String => "display_name", capabilities: Capabilities => "capabilities" });
catalog_struct!(Capabilities { structured_outputs: Structured => "structured_outputs" });
catalog_struct!(Structured { supported: bool => "supported" });

fn go_utf8(mut bytes: &[u8]) -> String {
	let mut output = String::new();
	loop {
		match std::str::from_utf8(bytes) {
			Ok(text) => {
				output.push_str(text);
				return output;
			}
			Err(error) => {
				output.push_str(std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap());
				output.push('\u{fffd}');
				bytes = &bytes[error.valid_up_to() + 1..];
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn model_ids_and_provider_filters_match_generation_contract() {
		for id in [
			"gpt-4o",
			"gpt-4.1-mini",
			"gpt-5",
			"ft:gpt-4o:account:custom",
			"o3-mini",
			"O9",
		] {
			assert!(openai_text(id), "{id}");
		}
		for id in [
			"gpt-3.5-turbo",
			"gpt-4",
			"gpt-4o-audio",
			"gpt-5-image",
			"o0",
			"embedding",
		] {
			assert!(!openai_text(id), "{id}");
		}
		assert_eq!(
			normalize_model("  models/gemini-2.5  ").as_deref(),
			Some("gemini-2.5")
		);
		assert!(normalize_model("bad\u{85}id").is_none());
		assert!(normalize_model(&"é".repeat(81)).is_none());
	}
	#[test]
	fn catalog_null_fields_and_malformed_types_follow_go() {
		let value = json_value(r#"{"data":[null,{"ID":"gpt-5","created":null}]}"#);
		let models: Vec<OpenAIModel> = array(&value, "data").unwrap();
		assert_eq!(models[0].id, "");
		assert_eq!(models[1].id, "gpt-5");
		assert_eq!(models[1].created, 0);
		assert!(array::<OpenAIModel>(&json_value(r#"{"data":[{"id":42}]}"#), "data").is_err());
		let value =
			json_value(r#"{"models":[{"supportedGenerationMethods":[null,"generateContent"]}]}"#);
		assert_eq!(
			array::<GoogleModel>(&value, "models").unwrap()[0].supported_generation_methods,
			["", "generateContent"]
		);
	}
	#[tokio::test]
	async fn provider_http_status_and_pagination() {
		use axum::{Router, extract::Query, routing::get};
		let server = Router::new().route("/google", get(|Query(query): Query<std::collections::HashMap<String,String>>| async move {
			if query.contains_key("pageToken") { r#"{"models":[{"name":"models/second","supportedGenerationMethods":["generateContent"]}]}"# }
			else { r#"{"models":[{"name":"models/first","supportedGenerationMethods":["generateContent"]}],"nextPageToken":"hello + world"}"# }
		}));
		let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
		let address = listener.local_addr().unwrap();
		let task = tokio::spawn(async move {
			axum::serve(listener, server).await.unwrap();
		});
		let catalog = Catalog::default().with_endpoints([
			String::new(),
			format!("http://{address}/google"),
			String::new(),
		]);
		let models = catalog.validate("google", "synthetic-key").await.unwrap();
		assert_eq!(
			models
				.iter()
				.map(|model| model.model.as_str())
				.collect::<Vec<_>>(),
			["first", "second"]
		);
		assert!(models[0].recommended);
		assert!(!models[1].recommended);
		task.abort();
	}
	fn json_value(value: &str) -> Value {
		serde_json::from_str(value).unwrap()
	}
}
