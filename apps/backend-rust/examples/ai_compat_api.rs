//! Synthetic provider fixture server for the Go oracle. Never deploy this example.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
	if std::env::var("TEST_RUST_DISPOSABLE_DATABASE").as_deref() != Ok("true") {
		return Err("requires an explicitly disposable test database".into());
	}
	let database = sqlx::postgres::PgPoolOptions::new()
		.max_connections(5)
		.connect(&std::env::var("DATABASE_URL")?)
		.await?;
	let base = std::env::var("TEST_PROVIDER_BASE_URL")?;
	let service = slidesage_backend::ai::Service::new(database.clone()).with_provider_endpoints([
		format!("{base}/openai"),
		format!("{base}/google"),
		format!("{base}/anthropic"),
	]);
	let secret = std::env::var("AUTH_SECRET")?;
	let state = slidesage_backend::http::ApiState {
		database,
		auth: slidesage_backend::auth::request::RequestAuth::new(
			secret.as_bytes(),
			"slidesage_token",
		),
		rate_limit_secret: secret,
		cache: None,
		objects: None,
		converter: None,
		payments: None,
		stock: None,
	};
	let app = slidesage_backend::ai::router_with_service(state, service);
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
	println!("http://{}", listener.local_addr()?);
	axum::serve(listener, app).await?;
	Ok(())
}
