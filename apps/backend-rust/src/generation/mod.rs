//! Durable generation, using the existing application tables and native River protocol.
mod drafting;
mod http;
mod input;
mod ledger;
mod provider;
mod worker;

pub use http::router;
pub use worker::{maintenance, worker_client};

use std::sync::Arc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error(transparent)]
	Database(#[from] sqlx::Error),
	#[error(transparent)]
	Queue(#[from] riverqueue::Error),
	#[error(transparent)]
	Converter(#[from] crate::converter_client::Error),
	#[error("{0}")]
	Invalid(String),
	#[error("{message}")]
	Provider { message: String, retryable: bool },
	#[error("Insufficient points")]
	Insufficient { balance: i64, required: i64 },
	#[error("Idempotency key was reused with a different request")]
	Conflict,
	#[error("generation point reservation is not active")]
	Inactive,
	#[error("presentation changed while generation was running")]
	Changed,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct JobArgs {
	pub job_id: String,
	#[serde(default, skip_serializing_if="String::is_empty")]
	pub traceparent: String,
	#[serde(default, skip_serializing_if="String::is_empty")]
	pub tracestate: String,
}
impl riverqueue::JobArgs for JobArgs {
	const KIND: &'static str = "presentation_generation_v1";
	fn default_insert_opts() -> riverqueue::InsertOpts {
		riverqueue::InsertOpts::default().with_queue("generation").with_max_attempts(3)
	}
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Payload {
	pub user_id: String,
	pub operation_id: String,
	pub presentation_id: String,
	pub kind: String,
	pub prompt: String,
	pub slide_count: i32,
	pub detail_level: String,
	pub tonality: String,
	#[serde(default, skip_serializing_if="Option::is_none")]
	pub research: Option<Value>,
	#[serde(default, skip_serializing_if="Option::is_none")]
	pub research_payload: Option<Value>,
	#[serde(default, skip_serializing_if="Option::is_none")]
	pub ai: Option<crate::ai::Selection>,
	#[serde(default, skip_serializing_if="Option::is_none")]
	pub current: Option<Value>,
	pub expected_revision: i32,
	pub quoted_millis: i64,
	#[serde(default)]
	pub request_hash: String,
	#[serde(default, skip_serializing_if="Option::is_none")]
	pub plan: Option<input::Plan>,
	#[serde(default, skip_serializing_if="String::is_empty")]
	pub theme: String,
	#[serde(default, skip_serializing_if="is_zero")]
	pub base_revision: i32,
	#[serde(default, skip_serializing_if="Vec::is_empty")]
	pub card_ids: Vec<String>,
}
fn is_zero(value: &i32) -> bool { *value == 0 }

#[derive(Clone)]
pub struct Service {
	pub database: PgPool,
	pub converter: Option<Arc<crate::converter_client::Converter>>,
	pub connections: crate::ai::Service,
	pub queue: riverqueue::Client,
	pub client: reqwest::Client,
}
impl Service {
	pub fn new(database: PgPool, converter: Option<Arc<crate::converter_client::Converter>>) -> Result<Self, Error> {
		Ok(Self {
			connections: crate::ai::Service::new(database.clone()),
			queue: riverqueue::Client::builder(database.clone()).build()?,
			database, converter,
			client: reqwest::Client::builder().timeout(std::time::Duration::from_secs(180)).build().expect("generation HTTP client"),
		})
	}
	pub async fn event(&self, job: &str, kind: &str, data: Value) -> Result<(), Error> {
		sqlx::query("INSERT INTO generation_job_events (job_id,event_type,payload) VALUES ($1,$2,$3::text::jsonb)").bind(job).bind(kind).bind(data.to_string()).execute(&self.database).await?;
		Ok(())
	}
	async fn stage(&self, job: &str, stage: &str, message: &str, completed: i32, total: i32) -> Result<(), Error> {
		let mut tx = self.database.begin().await?;
		sqlx::query("UPDATE generation_jobs SET stage=$1,progress_completed=$2,progress_total=$3,updated_at=NOW() WHERE id=$4").bind(stage).bind(completed).bind(total).bind(job).execute(&mut *tx).await?;
		ledger::event(&mut tx,job,"stage",json!({"stage":stage,"message":message,"completed":completed,"total":total})).await?;
		tx.commit().await?;
		Ok(())
	}
}
