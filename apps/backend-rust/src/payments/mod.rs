//! Native Razorpay checkout, capture verification, and atomic point credits.

mod input;
mod provider;
mod service;

use axum::{
	Router,
	body::{Body, Bytes, to_bytes},
	extract::{Request, State},
	http::{HeaderMap, StatusCode},
	response::{IntoResponse, Response},
	routing::post,
};
use serde_json::json;

use crate::http::ApiState;
pub use provider::{PaymentsClient, PaymentsConfig};

pub fn router(state: ApiState) -> Router {
	Router::new()
		.route("/billing/checkout", post(checkout))
		.route("/billing/verify", post(verify))
		.route("/billing/webhook", post(webhook))
		.with_state(state)
}

async fn checkout(State(state): State<ApiState>, request: Request) -> Response {
	let Some(user_id) = authenticated(&state, request.headers()) else {
		return error(StatusCode::UNAUTHORIZED, "Unauthorized");
	};
	let input = match decode(request.into_body(), 32 * 1024).await {
		Ok(input) => input,
		Err(response) => return response,
	};
	let input = match input::Checkout::parse(&input) {
		Ok(input) => input,
		Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid request body"),
	};
	if !matches!(
		input.pack.as_str(),
		"starter" | "pro" | "premium" | "custom"
	) {
		return error(StatusCode::BAD_REQUEST, "Invalid pack");
	}
	if input.pack == "custom"
		&& !input
			.quantity
			.is_some_and(|value| (25..=10000).contains(&value))
	{
		return error(StatusCode::BAD_REQUEST, "Custom quantity must be 25-10000");
	}
	let Some(client) = &state.payments else {
		return error(StatusCode::INTERNAL_SERVER_ERROR, "Failed to create order");
	};
	let order = match client
		.create_order(&user_id, &input.pack, input.quantity.unwrap_or(0))
		.await
	{
		Ok(order) => order,
		Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "Failed to create order"),
	};
	if service::record_order(&state.database, &user_id, &order)
		.await
		.is_err()
	{
		return error(StatusCode::INTERNAL_SERVER_ERROR, "Failed to create order");
	}
	response(
		StatusCode::OK,
		json!({"orderId": order.id, "amount": order.amount, "currency": "INR", "tokens": order.tokens, "keyId": client.key_id()}),
	)
}

async fn verify(State(state): State<ApiState>, request: Request) -> Response {
	let Some(user_id) = authenticated(&state, request.headers()) else {
		return error(StatusCode::UNAUTHORIZED, "Unauthorized");
	};
	let input = match decode(request.into_body(), 32 * 1024).await {
		Ok(input) => input,
		Err(response) => return response,
	};
	let input = match input::Verification::parse(&input) {
		Ok(input) => input,
		Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid request body"),
	};
	if [&input.order_id, &input.payment_id, &input.signature]
		.iter()
		.any(|value| value.trim().is_empty())
	{
		return error(StatusCode::BAD_REQUEST, "Missing payment details");
	}
	let Some(client) = &state.payments else {
		return error(StatusCode::BAD_REQUEST, "Invalid payment signature");
	};
	if !client.verify_payment(&input.order_id, &input.payment_id, &input.signature) {
		return error(StatusCode::BAD_REQUEST, "Invalid payment signature");
	}
	let order = match service::verification_order(
		&state.database,
		&input.order_id,
		&input.payment_id,
		&user_id,
	)
	.await
	{
		Ok(order) => order,
		Err(failure) => return fulfillment_error(failure),
	};
	if let Some(completed) = order.completed {
		return fulfilled(completed);
	}
	let payment = match client.fetch_captured_payment(&input.payment_id).await {
		Ok(payment) => payment,
		Err(_) => {
			return error(
				StatusCode::INTERNAL_SERVER_ERROR,
				"Payment verification failed",
			);
		}
	};
	let Some(payment) = payment.filter(|payment| {
		payment.id == input.payment_id
			&& payment.order_id == input.order_id
			&& payment.amount == order.amount
	}) else {
		return error(
			StatusCode::BAD_REQUEST,
			"Payment details do not match order",
		);
	};
	match service::fulfill(&state.database, &payment, &user_id).await {
		Ok(completed) => fulfilled(completed),
		Err(failure) => fulfillment_error(failure),
	}
}

async fn webhook(State(state): State<ApiState>, request: Request) -> Response {
	let signature = request
		.headers()
		.get("x-razorpay-signature")
		.and_then(|value| value.to_str().ok())
		.unwrap_or("")
		.to_owned();
	let raw = match read(request.into_body(), 256 * 1024).await {
		Ok(raw) => raw,
		Err(status) => return error(status, "Request body is too large"),
	};
	if !state
		.payments
		.as_ref()
		.is_some_and(|client| client.verify_webhook(&raw, &signature))
	{
		return error(StatusCode::BAD_REQUEST, "Invalid webhook signature");
	}
	let parsed = match decode(Body::from(raw), 256 * 1024).await {
		Ok(parsed) => parsed,
		Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid captured payment"),
	};
	let payment = match input::captured_webhook(&parsed) {
		Ok(payment) => payment,
		Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid captured payment"),
	};
	if let Some(payment) = payment {
		match service::fulfill(&state.database, &payment, "").await {
			Ok(_) => {}
			Err(service::Error::NotFound) => {
				return error(StatusCode::SERVICE_UNAVAILABLE, "Order not found");
			}
			Err(failure) => return fulfillment_error(failure),
		}
	}
	response(StatusCode::OK, json!({"status": "ok"}))
}

fn authenticated(state: &ApiState, headers: &HeaderMap) -> Option<String> {
	state
		.auth
		.user_id(headers)
		.filter(|value| !value.trim().is_empty())
}

async fn read(body: Body, limit: usize) -> Result<Bytes, StatusCode> {
	to_bytes(body, limit).await.map_err(|failure| {
		use std::error::Error;
		if failure
			.source()
			.is_some_and(|cause| cause.is::<http_body_util::LengthLimitError>())
		{
			StatusCode::PAYLOAD_TOO_LARGE
		} else {
			StatusCode::BAD_REQUEST
		}
	})
}

async fn decode(body: Body, limit: usize) -> Result<input::Value, Response> {
	let raw = read(body, limit)
		.await
		.map_err(|status| error(status, "Invalid request body"))?;
	crate::http::json::decode(Body::from(raw), limit)
		.await
		.map_err(|_| error(StatusCode::BAD_REQUEST, "Invalid request body"))
}

fn fulfilled(value: service::Fulfillment) -> Response {
	response(
		StatusCode::OK,
		json!({"success": true, "tokens_awarded": value.tokens, "new_balance": value.balance}),
	)
}

fn fulfillment_error(failure: service::Error) -> Response {
	let (status, message) = match failure {
		service::Error::NotFound => (StatusCode::NOT_FOUND, "Order not found"),
		service::Error::Unauthorized => (StatusCode::FORBIDDEN, "Unauthorized"),
		service::Error::Invalid => (
			StatusCode::BAD_REQUEST,
			"Payment details do not match order",
		),
		service::Error::Conflict => (
			StatusCode::CONFLICT,
			"Payment is already linked differently",
		),
		service::Error::Database => (
			StatusCode::INTERNAL_SERVER_ERROR,
			"Payment verification failed",
		),
	};
	error(status, message)
}

fn error(status: StatusCode, message: &str) -> Response {
	response(status, json!({"error": {"message": message}}))
}

fn response(status: StatusCode, body: serde_json::Value) -> Response {
	(
		status,
		[("content-type", "application/json; charset=utf-8")],
		format!("{body}\n"),
	)
		.into_response()
}
