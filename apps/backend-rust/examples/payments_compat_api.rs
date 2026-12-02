//! Synthetic provider fixture for the live Go oracle. Never use real credentials.
use std::{io, sync::Arc};

use slidesage_backend::{
	auth::request::RequestAuth,
	http::ApiState,
	payments::{PaymentsClient, PaymentsConfig},
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
	if std::env::var("TEST_RUST_DISPOSABLE_DATABASE").as_deref() != Ok("true") {
		return Err(io::Error::other(
			"payment fixture requires TEST_RUST_DISPOSABLE_DATABASE=true",
		)
		.into());
	}
	let database = sqlx::postgres::PgPoolOptions::new()
		.max_connections(8)
		.connect(&std::env::var("TEST_DATABASE_URL")?)
		.await?;
	let payments = PaymentsClient::new(PaymentsConfig {
		key_id: "test_razorpay_key".to_owned(),
		key_secret: "test_razorpay_secret".to_owned(),
		webhook_secret: "test_razorpay_webhook_secret".to_owned(),
		base_url: std::env::var("TEST_PROVIDER_BASE_URL")?,
	})?;
	let state = ApiState {
		database,
		auth: RequestAuth::new(
			std::env::var("TEST_AUTH_SECRET")?.as_bytes(),
			&std::env::var("TEST_COOKIE_NAME").unwrap_or_else(|_| "slidesage_token".to_owned()),
		),
		rate_limit_secret: String::new(),
		cache: None,
		objects: None,
		payments: Some(Arc::new(payments)),
		stock: None,
		converter: None,
	};
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
	println!("http://{}", listener.local_addr()?);
	axum::serve(listener, slidesage_backend::payments::router(state)).await?;
	Ok(())
}
