use std::{sync::Arc, time::Duration};

use hmac::{Hmac, Mac};
use rand::RngCore;
use serde_json::json;
use sha2::Sha256;

use super::input::{self, CapturedPayment, ProviderOrder, Value};

pub struct PaymentsConfig {
	pub key_id: String,
	pub key_secret: String,
	pub webhook_secret: String,
	pub base_url: String,
}

pub struct PaymentsClient {
	config: PaymentsConfig,
	http: reqwest::Client,
}

pub(super) struct Order {
	pub id: String,
	pub amount: i64,
	pub tokens: i64,
}

impl PaymentsClient {
	pub fn new(config: PaymentsConfig) -> Result<Self, reqwest::Error> {
		Ok(Self {
			config,
			http: reqwest::Client::builder()
				.timeout(Duration::from_secs(15))
				.build()?,
		})
	}

	pub fn from_env() -> Result<Option<Arc<Self>>, Box<dyn std::error::Error + Send + Sync>> {
		let config = PaymentsConfig {
			key_id: std::env::var("RAZORPAY_KEY_ID").unwrap_or_default(),
			key_secret: std::env::var("RAZORPAY_KEY_SECRET").unwrap_or_default(),
			webhook_secret: std::env::var("RAZORPAY_WEBHOOK_SECRET").unwrap_or_default(),
			base_url: "https://api.razorpay.com/v1".to_owned(),
		};
		if config.key_id.is_empty()
			&& config.key_secret.is_empty()
			&& config.webhook_secret.is_empty()
		{
			return Ok(None);
		}
		if config.key_id.is_empty()
			|| config.key_secret.is_empty()
			|| config.webhook_secret.is_empty()
		{
			return Err(
				"RAZORPAY_KEY_ID, RAZORPAY_KEY_SECRET, and RAZORPAY_WEBHOOK_SECRET must be set"
					.into(),
			);
		}
		Ok(Some(Arc::new(Self::new(config)?)))
	}

	pub(super) fn key_id(&self) -> &str {
		&self.config.key_id
	}

	pub(super) async fn create_order(
		&self,
		user_id: &str,
		pack: &str,
		quantity: i64,
	) -> Result<Order, ()> {
		let (tokens, amount) = price(pack, quantity).ok_or(())?;
		let mut random = [0_u8; 16];
		rand::rng().fill_bytes(&mut random);
		let receipt = format!("rcpt_{}", hex::encode(random));
		let payload = json!({"amount": amount, "currency": "INR", "receipt": receipt, "notes": {"userId": user_id, "pack": pack, "tokens": tokens.to_string()}, "partial_payment": false});
		let value = self
			.request(reqwest::Method::POST, "/orders", Some(&payload))
			.await?;
		let response = ProviderOrder::parse(&value)?;
		if response.id.is_empty()
			|| response.entity != "order"
			|| response.amount != amount
			|| response.amount_due != amount
			|| response.amount_paid != 0
			|| response.currency != "INR"
			|| response.receipt != receipt
			|| response.status != "created"
			|| response.partial_payment
		{
			return Err(());
		}
		Ok(Order {
			id: response.id,
			amount,
			tokens,
		})
	}

	pub(super) async fn fetch_captured_payment(
		&self,
		payment_id: &str,
	) -> Result<Option<CapturedPayment>, ()> {
		if !payment_id.strip_prefix("pay_").is_some_and(|suffix| {
			(6..=80).contains(&suffix.len())
				&& suffix.bytes().all(|value| value.is_ascii_alphanumeric())
		}) {
			return Err(());
		}
		let value = self
			.request(
				reqwest::Method::GET,
				&format!("/payments/{payment_id}"),
				None,
			)
			.await?;
		input::captured_payment(&value)
	}

	async fn request(
		&self,
		method: reqwest::Method,
		path: &str,
		payload: Option<&serde_json::Value>,
	) -> Result<Value, ()> {
		if self.config.key_id.is_empty() || self.config.key_secret.is_empty() {
			return Err(());
		}
		let base = self.config.base_url.trim_end_matches('/');
		let base = if base.is_empty() {
			"https://api.razorpay.com/v1"
		} else {
			base
		};
		let mut request = self
			.http
			.request(method, format!("{base}{path}"))
			.basic_auth(&self.config.key_id, Some(&self.config.key_secret))
			.header("accept", "application/json");
		if let Some(payload) = payload {
			request = request.json(payload);
		}
		let mut response = request.send().await.map_err(|_| ())?;
		if !response.status().is_success() {
			return Err(());
		}
		// encoding/json decodes one value from a reader limited to 1 MiB. It does
		// not reject trailing JSON values after a complete provider response.
		let mut bytes = Vec::new();
		while bytes.len() < (1 << 20) {
			let Some(chunk) = response.chunk().await.map_err(|_| ())? else {
				break;
			};
			bytes.extend_from_slice(&chunk[..chunk.len().min((1 << 20) - bytes.len())]);
			match provider_value(&bytes) {
				Ok(value) => return Ok(value),
				Err(error) if error.is_eof() => {}
				Err(_) => return Err(()),
			}
		}
		provider_value(&bytes).map_err(|_| ())
	}

	pub(super) fn verify_payment(&self, order_id: &str, payment_id: &str, signature: &str) -> bool {
		verify_signature(
			&self.config.key_secret,
			format!("{order_id}|{payment_id}").as_bytes(),
			signature,
		)
	}
	pub(super) fn verify_webhook(&self, raw: &[u8], signature: &str) -> bool {
		verify_signature(&self.config.webhook_secret, raw, signature)
	}
}

fn provider_value(bytes: &[u8]) -> Result<Value, serde_json::Error> {
	// The shared decoder performs Go's invalid UTF-8 and lone-surrogate
	// replacement. Decode only the first value, without waiting for trailing data.
	let text = crate::http::json::go_utf8(bytes);
	let text = crate::http::json::replace_lone_surrogates(&text);
	serde::Deserialize::deserialize(&mut serde_json::Deserializer::from_str(&text))
}

fn verify_signature(secret: &str, raw: &[u8], signature: &str) -> bool {
	if secret.is_empty() || signature.len() != 64 {
		return false;
	}
	let Ok(actual) = hex::decode(signature) else {
		return false;
	};
	let mut mac =
		Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any length");
	mac.update(raw);
	mac.verify_slice(&actual).is_ok()
}

fn price(pack: &str, quantity: i64) -> Option<(i64, i64)> {
	match pack {
		"starter" => Some((25, 5000)),
		"pro" => Some((250, 45000)),
		"premium" => Some((625, 100000)),
		"custom" if (25..=10000).contains(&quantity) => {
			let discount = if quantity >= 625 {
				0.8
			} else if quantity >= 250 {
				0.9
			} else {
				1.0
			};
			Some((quantity, ((quantity * 200) as f64 * discount) as i64))
		}
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn exact_pack_discounts_and_signature_bytes() {
		for (quantity, amount) in [
			(25, 5000),
			(249, 49800),
			(250, 45000),
			(624, 112320),
			(625, 100000),
			(10000, 1600000),
		] {
			assert_eq!(price("custom", quantity), Some((quantity, amount)));
		}
		assert_eq!(price("custom", 24), None);
		let signature = "863467872e3bf30f778859597e5dcab8c63849c543e940422d044303cad1c8c2";
		assert!(verify_signature(
			"secret",
			b"order_123|pay_123456",
			signature
		));
		assert!(verify_signature(
			"secret",
			b"order_123|pay_123456",
			&signature.to_uppercase()
		));
		assert!(!verify_signature("", b"order_123|pay_123456", signature));
		assert!(!verify_signature(
			"secret",
			b"order_123|pay_123456\n",
			signature
		));
	}
}
