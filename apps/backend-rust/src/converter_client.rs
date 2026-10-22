//! Private HTTP client for the independently deployed native conversion service.
use std::{collections::BTreeMap, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

#[derive(Clone)]
pub struct Converter {
	base: String,
	client: reqwest::Client,
}

#[derive(Debug)]
pub struct Error {
	pub status: u16,
	pub message: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Issue {
	pub path: String,
	pub message: String,
}

#[derive(Deserialize)]
pub struct Validation {
	pub document: Option<Box<RawValue>>,
	pub issue: Option<Issue>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct DraftInput {
	pub position: i32,
	pub takeaway: String,
	pub role: String,
	pub draft: serde_json::Value,
}

#[derive(Deserialize)]
pub struct CardResult {
	pub position: i32,
	pub card: Option<serde_json::Value>,
	pub issue: Option<Issue>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportAsset {
	pub mime_type: String,
	pub width: i32,
	pub height: i32,
	pub data: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub source: Option<Box<RawValue>>,
}

#[derive(Serialize)]
pub struct ExportSource {
	pub url: String,
	#[serde(skip_serializing_if = "String::is_empty")]
	pub title: String,
}

impl std::fmt::Display for Error {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "card converter returned {}: {}", self.status, self.message)
	}
}
impl std::error::Error for Error {}

#[derive(Deserialize)]
pub struct Template {
	pub document: Box<RawValue>,
	pub assets: BTreeMap<String, TemplateAsset>,
}

#[derive(Deserialize)]
pub struct TemplateAsset {
	pub url: String,
	pub width: i64,
	pub height: i64,
	pub source: AssetSource,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetSource {
	#[serde(rename = "type", default)]
	pub kind: String,
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub provider: String,
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub provider_id: String,
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub photographer: String,
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub photographer_url: String,
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub page_url: String,
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub license: String,
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub query: String,
}

impl Converter {
	pub async fn schema(&self) -> Result<serde_json::Value, Error> {
		let response = self.client.get(format!("{}/v1/schema", self.base)).header("X-Card-Schema-Version", "3").send().await.map_err(network_failure)?;
		let status = response.status().as_u16();
		let raw = bounded_body(response, 4 << 20).await?;
		if !(200..300).contains(&status) { return Err(failure(status, &raw)); }
		decode(&raw)
	}

	pub async fn cards(&self, operation: &str, sources: &[String], assets: &[String], cards: &[DraftInput]) -> Result<Vec<CardResult>, Error> {
		#[derive(Deserialize)]
		struct Output { results: Vec<CardResult> }
		let (status, raw) = self.post("/v1/cards", &serde_json::json!({"operationId":operation,"sourceIds":sources,"assetIds":assets,"cards":cards})).await?;
		if !(200..300).contains(&status) { return Err(failure(status, &raw)); }
		let output: Output = decode(&raw)?;
		if output.results.len() != cards.len() { return Err(Error { status: 502, message: format!("returned {} results for {} cards", output.results.len(), cards.len()) }); }
		Ok(output.results)
	}

	pub async fn assemble(&self, title: &str, theme: &str, cards: &[serde_json::Value], assets: &[String]) -> Result<Validation, Error> {
		let (status, raw) = self.post("/v1/documents", &serde_json::json!({"title":title,"theme":theme,"cards":cards,"assetIds":assets})).await?;
		if !(200..300).contains(&status) && status != 422 { return Err(failure(status, &raw)); }
		decode(&raw)
	}

	pub async fn drafts(&self, document: &RawValue, assets: &[String]) -> Result<BTreeMap<String, serde_json::Value>, Error> {
		#[derive(Deserialize)]
		struct Output { cards: BTreeMap<String, serde_json::Value> }
		let (status, raw) = self.post("/v1/documents/drafts", &serde_json::json!({"document":document,"assetIds":assets})).await?;
		if !(200..300).contains(&status) { return Err(failure(status, &raw)); }
		Ok(decode::<Output>(&raw)?.cards)
	}

	pub async fn pptx(&self, document: &RawValue, assets: &BTreeMap<String, ExportAsset>, sources: &[ExportSource]) -> Result<(Vec<u8>, Option<Issue>), Error> {
		let response = self.client.post(format!("{}/v1/documents/pptx", self.base)).header("X-Card-Schema-Version", "3").json(&serde_json::json!({"document":document,"assets":assets,"sources":sources})).send().await.map_err(network_failure)?;
		let status = response.status().as_u16();
		let raw = bounded_body(response, 256 << 20).await?;
		if status == 422 {
			let issue = serde_json::from_slice::<Validation>(&raw).ok().and_then(|output|output.issue).unwrap_or(Issue { path: "document".into(), message: "failed validation".into() });
			return Ok((Vec::new(), Some(issue)));
		}
		if !(200..300).contains(&status) { return Err(failure(status, &raw)); }
		Ok((raw, None))
	}
	pub fn from_env() -> Option<Self> {
		let base = std::env::var("CARD_CONVERTER_URL").unwrap_or_default();
		Self::new(base.trim().trim_end_matches('/'))
	}

	pub fn new(base: &str) -> Option<Self> {
		if base.is_empty() {
			return None;
		}
		Some(Self {
			base: base.trim_end_matches('/').to_owned(),
			client: reqwest::Client::builder()
				.timeout(Duration::from_secs(20))
				.build()
				.expect("HTTP client"),
		})
	}

	pub async fn validate(
		&self,
		document: &RawValue,
		assets: &[String],
	) -> Result<Validation, Error> {
		#[derive(Serialize)]
		#[serde(rename_all = "camelCase")]
		struct Input<'a> {
			document: &'a RawValue,
			asset_ids: &'a [String],
		}
		let (status, raw) = self
			.post(
				"/v1/documents/validate",
				&Input {
					document,
					asset_ids: assets,
				},
			)
			.await?;
		if !(200..300).contains(&status) && status != 422 {
			return Err(failure(status, &raw));
		}
		serde_json::from_slice(&raw).map_err(|_| Error {
			status: 502,
			message: "response was not JSON".into(),
		})
	}

	pub async fn template(&self, id: &str) -> Result<Template, Error> {
		let (status, raw) = self
			.post("/v1/templates", &serde_json::json!({"templateId": id}))
			.await?;
		if !(200..300).contains(&status) {
			return Err(failure(status, &raw));
		}
		serde_json::from_slice(&raw).map_err(|_| Error {
			status: 502,
			message: "response was not JSON".into(),
		})
	}

	async fn post(&self, path: &str, input: &impl Serialize) -> Result<(u16, Vec<u8>), Error> {
		let mut response = self
			.client
			.post(format!("{}{path}", self.base))
			.header("X-Card-Schema-Version", "3")
			.json(input)
			.send()
			.await
			.map_err(|error| Error {
				status: 502,
				message: error.to_string(),
			})?;
		let status = response.status().as_u16();
		let mut raw = Vec::new();
		while let Some(chunk) = response.chunk().await.map_err(|error| Error {
			status: 502,
			message: error.to_string(),
		})? {
			let remaining = (4 << 20) - raw.len();
			raw.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
			if raw.len() == 4 << 20 {
				break;
			}
		}
		Ok((status, raw))
	}
}

fn network_failure(error: reqwest::Error) -> Error { Error { status: 502, message: error.to_string() } }
fn decode<T: serde::de::DeserializeOwned>(raw: &[u8]) -> Result<T, Error> { serde_json::from_slice(raw).map_err(|_| Error { status: 502, message: "response was not JSON".into() }) }
async fn bounded_body(mut response: reqwest::Response, maximum: usize) -> Result<Vec<u8>, Error> {
	let mut raw = Vec::new();
	while let Some(chunk) = response.chunk().await.map_err(network_failure)? {
		if raw.len() + chunk.len() > maximum { return Err(Error { status: 502, message: "export is too large".into() }); }
		raw.extend_from_slice(&chunk);
	}
	Ok(raw)
}

fn failure(status: u16, raw: &[u8]) -> Error {
	let message = serde_json::from_slice::<serde_json::Value>(raw)
		.ok()
		.and_then(|value| {
			value
				.get("error")
				.and_then(|value| value.as_str())
				.map(str::to_owned)
		})
		.unwrap_or_default();
	Error { status, message }
}
