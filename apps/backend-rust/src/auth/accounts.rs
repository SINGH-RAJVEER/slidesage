//! Account creation, one-use email codes and authenticated profile mutations.

use std::{collections::HashMap, fmt, sync::Arc, time::Duration};

use axum::{Extension, Router, body::Body, extract::State, http::{HeaderMap, StatusCode}, response::{IntoResponse, Response}, routing::{post, put}};
use chrono::{NaiveDateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Deserializer, de::{self, MapAccess, Visitor}};
use serde_json::json;
use sqlx::{Postgres, Transaction};
use subtle::ConstantTimeEq;

use super::{http::{User, authenticate, response}, sign_in::{normalize_email, user_by_email}};
use crate::http::ApiState;

const LIMIT: usize = 32 << 10;

#[derive(Debug)]
pub(super) enum Error {
	Message(String), NotFound, Credentials, EmailInUse, InvalidOtp, Delivery(String), AccountNotFound,
}
impl From<sqlx::Error> for Error {
	fn from(error: sqlx::Error) -> Self {
		match error {
			sqlx::Error::RowNotFound => Self::NotFound,
			sqlx::Error::PoolClosed => Self::Message("sql: database is closed".into()),
			sqlx::Error::Database(error) => Self::Message(format!("ERROR: {} (SQLSTATE {})", error.message(), error.code().unwrap_or_default())),
			error => Self::Message(error.to_string()),
		}
	}
}
impl Error {
	pub(super) fn response(self) -> Response {
		match self {
			Self::Message(message) => error(StatusCode::BAD_REQUEST, message.trim()),
			Self::NotFound => error(StatusCode::NOT_FOUND, "User not found"),
			Self::Credentials => error(StatusCode::BAD_REQUEST, "Current password is incorrect"),
			Self::EmailInUse => error(StatusCode::BAD_REQUEST, "Email already in use"),
			Self::InvalidOtp => error(StatusCode::BAD_REQUEST, "Verification code is invalid or expired"),
			Self::Delivery(detail) => { eprintln!("email delivery failed: {detail}"); error(StatusCode::SERVICE_UNAVAILABLE, "Email delivery is temporarily unavailable") },
			Self::AccountNotFound => coded(StatusCode::NOT_FOUND, "No account exists for this email address. Create an account to continue.", "ACCOUNT_NOT_FOUND"),
		}
	}
}
pub(super) fn error(status: StatusCode, message: &str) -> Response { status_response(status, json!({"error":{"message":message}})) }
fn coded(status: StatusCode, message: &str, code: &str) -> Response { status_response(status, json!({"message":message,"code":code})) }
fn status_response(status: StatusCode, value: serde_json::Value) -> Response { let mut result = response(value); *result.status_mut() = status; result }

/// The endpoint is constructor-injected in provider tests; production uses Resend.
#[derive(Clone)]
pub struct Mailer { client: reqwest::Client, api_key: String, from: String, endpoint: String }
impl Mailer {
	pub fn from_env() -> Self {
		Self { client: reqwest::Client::builder().timeout(Duration::from_secs(10)).build().expect("valid email HTTP client"), api_key: std::env::var("RESEND_API_KEY").unwrap_or_default(), from: std::env::var("RESEND_FROM_EMAIL").unwrap_or_default(), endpoint: "https://api.resend.com/emails".into() }
	}
	pub fn with_endpoint(mut self, endpoint: String) -> Self { self.endpoint = endpoint; self }
	async fn send(&self, user: &User, email: &str, code: &str, purpose: &str) -> Result<(), Error> {
		if self.api_key.trim().is_empty() { return Err(Error::Delivery("email service is not configured".into())); }
		let mut from = self.from.trim();
		if from.is_empty() { from = "onboarding@resend.dev"; }
		if from.len() >= 2 && ((from.starts_with('"') && from.ends_with('"')) || (from.starts_with('\'') && from.ends_with('\''))) { from = from[1..from.len()-1].trim(); }
		if !mailparse::addrparse(from).is_ok_and(|addresses| addresses.len() == 1 && matches!(addresses.first(), Some(mailparse::MailAddr::Single(_)))) { return Err(Error::Delivery("RESEND_FROM_EMAIL is invalid".into())); }
		let subject = match purpose { "forget-password" => "Set or reset your Slide Sage password", "sign-in" => "Your Slide Sage sign-in code", _ => "Verify your Slide Sage email" };
		let name = user.name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;");
		let payload = json!({"from":from,"to":email,"subject":subject,"html":format!("<p>Hello {name},</p><p>Your Slide Sage verification code is <strong>{code}</strong>.</p><p>This code expires in 15 minutes.</p>")});
		let mut reply = self.client.post(&self.endpoint).bearer_auth(&self.api_key).json(&payload).send().await.map_err(|error| Error::Delivery(error.to_string()))?;
		if reply.status().is_success() { return Ok(()); }
		let status = reply.status();
		let mut raw = Vec::new();
		while let Some(chunk) = reply.chunk().await.map_err(|error| Error::Delivery(error.to_string()))? { raw.extend_from_slice(&chunk[..chunk.len().min((64 << 10)-raw.len())]); if raw.len() == 64 << 10 { break; } }
		let value: serde_json::Value = serde_json::from_slice(&raw).unwrap_or_default();
		let mut detail = value["message"].as_str().unwrap_or_default().trim().to_owned();
		if let Some(name) = value["name"].as_str().filter(|name| !name.is_empty()) { detail = format!("{name}: {detail}"); }
		if detail.is_empty() { detail = status.canonical_reason().unwrap_or_default().into(); }
		Err(Error::Delivery(format!("resend returned {} ({detail})", status.as_u16())))
	}
}

pub(super) fn routes(state: ApiState) -> Router<ApiState> { routes_with_mailer(state, Mailer::from_env()) }
pub fn routes_with_mailer(state: ApiState, mailer: Mailer) -> Router<ApiState> {
	let public = Router::new()
		.route("/auth/sign-up/email", post(sign_up))
		.route("/auth/sign-in/email-otp", post(sign_in_otp))
		.route("/auth/email-otp/send-verification-otp", post(send_otp))
		.route("/auth/email-otp/verify-email", post(verify_email))
		.route("/auth/email-otp/request-password-reset", post(request_reset))
		.route("/auth/email-otp/reset-password", post(reset_password))
		;
	public.route("/profile", put(update_profile)).route("/profile/email/verify", post(verify_change))
		.route_layer(axum::middleware::from_fn_with_state(state, super::sign_in::protect))
		.layer(Extension(Arc::new(mailer)))
}

#[derive(Default)]
pub(super) struct Input<const KIND: u8> { fields: HashMap<String, Option<String>>, remember: Option<bool> }
impl<const KIND: u8> Input<KIND> {
	pub(super) fn text(&self, key: &str) -> &str { self.fields.get(key).and_then(Option::as_deref).unwrap_or_default() }
	fn pointer(&self, key: &str) -> Option<&str> { self.fields.get(key).and_then(Option::as_deref) }
}
impl<'de, const KIND: u8> Deserialize<'de> for Input<KIND> {
	fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
		struct Object<const KIND: u8>;
		impl<'de, const KIND: u8> Visitor<'de> for Object<KIND> {
			type Value = Input<KIND>;
			fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("an object or null") }
			fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok(Input::default()) }
			fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
				let mut input = Input::default();
				let allowed: &[&str] = match KIND { 0 => &["name","email","password"], 1 => &["email","type"], 2 | 7 => &["email","otp"], 6 => &["email"], 8 => &["imageurl"], 9 => &["provider","callbackurl"], 3 => &["email","otp","password"], 4 => &["email","otp","password","rememberme"], 5 => &["name","email","currentpassword","newpassword","landingpage"], _ => &[] };
				while let Some(key) = map.next_key::<String>()? {
					let key = key.replace('ſ', "s").replace('K', "k").to_ascii_lowercase();
					if !allowed.contains(&key.as_str()) { return Err(de::Error::custom("unknown field")); }
					if key == "rememberme" { input.remember = map.next_value()?; continue; }
					let value: Option<String> = map.next_value()?;
					if value.is_some() || (KIND == 5 && key != "currentpassword") { input.fields.insert(key, value); }
				}
				Ok(input)
			}
		}
		decoder.deserialize_any(Object::<KIND>)
	}
}
pub(super) async fn input<const KIND: u8>(body: Body) -> Result<Input<KIND>, Response> {
	crate::http::json::decode(body, LIMIT).await.map_err(|cause| match cause {
		crate::http::json::ReadError::TooLarge => error(StatusCode::PAYLOAD_TOO_LARGE, "Request body is too large"),
		_ => error(StatusCode::BAD_REQUEST, "Invalid request body"),
	})
}

struct DbUser { id: String, name: String, email: String, email_verified: bool, image: Option<String>, slide_tokens: f64, landing_page: String, created_at: NaiveDateTime, updated_at: NaiveDateTime }
impl From<DbUser> for User {
	fn from(row: DbUser) -> Self { Self { id:row.id,name:row.name,email:row.email,email_verified:row.email_verified,image:row.image,slide_tokens:row.slide_tokens,landing_page:row.landing_page,created_at:crate::rfc3339_nano(row.created_at.and_utc()),updated_at:crate::rfc3339_nano(row.updated_at.and_utc()) } }
}
pub(super) async fn user_by_id(state: &ApiState, id: &str) -> Result<User, Error> {
	sqlx::query_as!(DbUser, "SELECT id, name, email, email_verified, image, balance_millis::double precision / 1000 AS \"slide_tokens!\", landing_page, created_at, updated_at FROM users WHERE id = $1",id).fetch_one(&state.database).await.map(User::from).map_err(Into::into)
}
async fn credentials(state: &ApiState, id: &str) -> Result<(String,String), Error> {
	let row = sqlx::query!("SELECT id, password FROM accounts WHERE user_id = $1 AND provider_id = 'credential' AND password IS NOT NULL ORDER BY created_at DESC LIMIT 1",id).fetch_one(&state.database).await?;
	Ok((row.id,row.password.unwrap_or_default()))
}
async fn hash(password: &str) -> Result<String, Error> { super::password::hash(password.to_owned()).await.map_err(|cause| Error::Message(cause.to_string())) }

async fn sign_up(State(state): State<ApiState>, body: Body) -> Response {
	let input = match input::<0>(body).await { Ok(value) => value, Err(reply) => return reply };
	match create_user(&state, input.text("name"), input.text("email"), input.text("password")).await { Ok(user) => response(json!({"user":user})), Err(SignUpError::Unverified) => coded(StatusCode::CONFLICT,"email address is not verified","EMAIL_NOT_VERIFIED"), Err(SignUpError::Other(error)) => error.response() }
}
enum SignUpError { Unverified, Other(Error) }
impl From<Error> for SignUpError { fn from(value: Error) -> Self { Self::Other(value) } }
impl From<sqlx::Error> for SignUpError { fn from(value: sqlx::Error) -> Self { Self::Other(value.into()) } }
async fn create_user(state: &ApiState, name: &str, email: &str, password: &str) -> Result<User, SignUpError> {
	let name = name.trim(); let email = normalize_email(email);
	if name.is_empty() || name.len() > 100 || email.is_empty() || (!password.is_empty() && password.len() < 8) { return Err(Error::Message("name and valid email are required, and a password must have at least 8 characters".into()).into()); }
	if let Some(existing) = user_by_email(state,&email).await? { return Err(if existing.email_verified { Error::EmailInUse.into() } else { SignUpError::Unverified }); }
	let password = if password.is_empty() { String::new() } else { hash(password).await? };
	let now = Utc::now(); let id = uuid::Uuid::new_v4().to_string(); let account = uuid::Uuid::new_v4().to_string();
	let mut tx = state.database.begin().await?;
	sqlx::query!("INSERT INTO users (id, name, email, email_verified, image, balance_millis, created_at, updated_at) VALUES ($1, $2, $3, false, NULL, 50000, $4, $4)",id,name,email,now.naive_utc()).execute(&mut *tx).await?;
	sqlx::query!("INSERT INTO point_ledger (id, user_id, entry_type, delta_millis, balance_after_millis) VALUES (md5(random()::text || clock_timestamp()::text), $1, 'signup_credit', 50000, 50000)",id).execute(&mut *tx).await?;
	if !password.is_empty() { insert_credential(&mut tx,&account,&id,&password).await?; }
	tx.commit().await?;
	Ok(User{id,name:name.into(),email,email_verified:false,image:None,slide_tokens:50.,landing_page:String::new(),created_at:crate::rfc3339_nano(now),updated_at:crate::rfc3339_nano(now)})
}
async fn insert_credential(tx: &mut Transaction<'_,Postgres>, account: &str, user: &str, password: &str) -> Result<(),sqlx::Error> {
	sqlx::query!("INSERT INTO accounts (id, account_id, provider_id, user_id, password, created_at, updated_at) VALUES ($1, $2, 'credential', $2, $3, NOW(), NOW())",account,user,password).execute(&mut **tx).await?; Ok(())
}

async fn replace_verification(state: &ApiState, user: &User, email: &str, identifier: &str, prefix: &str, purpose: &str, mailer: &Mailer) -> Result<(),Error> {
	let mut random = [0;4]; rand::rng().fill_bytes(&mut random); let code = format!("{:06}",u32::from_be_bytes(random)%1_000_000);
	let id = uuid::Uuid::new_v4().to_string(); let now = Utc::now().naive_utc(); let expires = now + chrono::Duration::minutes(15); let digest = state.auth.otp_hash(&user.id,email,&code);
	let mut tx = state.database.begin().await?;
	sqlx::query!("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",prefix).execute(&mut *tx).await?;
	let pattern = format!("{prefix}%");
	sqlx::query!("DELETE FROM verifications WHERE identifier LIKE $1",pattern).execute(&mut *tx).await?;
	sqlx::query!("INSERT INTO verifications (id, identifier, value, expires_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$5)",id,identifier,digest,expires,now).execute(&mut *tx).await?;
	tx.commit().await?;
	if let Err(error) = mailer.send(user,email,&code,purpose).await { let _ = sqlx::query!("DELETE FROM verifications WHERE id = $1",id).execute(&state.database).await; return Err(error); }
	Ok(())
}
async fn send_code(state: &ApiState, mailer: &Mailer, email: &str, purpose: &str) -> Result<(),Error> {
	let email = normalize_email(email); if email.is_empty() { return Err(Error::Message("enter a valid email address".into())); }
	let user = user_by_email(state,&email).await?.ok_or(if purpose == "email-verification" { Error::NotFound } else { Error::AccountNotFound })?;
	let identifier = format!("{purpose}-otp-{email}");
	replace_verification(state,&user,&email,&identifier,&identifier,purpose,mailer).await
}
async fn send_otp(State(state): State<ApiState>, Extension(mailer): Extension<Arc<Mailer>>, body: Body) -> Response {
	let input = match input::<1>(body).await { Ok(value) => value, Err(reply) => return reply };
	let purpose = match input.text("type") { "" | "email-verification" => "email-verification", "sign-in" => "sign-in", _ => return error(StatusCode::BAD_REQUEST,"Unsupported verification type") };
	match send_code(&state,&mailer,input.text("email"),purpose).await { Ok(()) => response(json!({"success":true})), Err(error) => error.response() }
}
async fn request_reset(State(state): State<ApiState>, Extension(mailer): Extension<Arc<Mailer>>, body: Body) -> Response {
	let input = match input::<6>(body).await { Ok(value) => value, Err(reply) => return reply };
	match send_code(&state,&mailer,input.text("email"),"forget-password").await { Ok(()) => response(json!({"success":true})), Err(error) => error.response() }
}

fn valid_code(code: &str) -> bool { code.len() == 6 && code.bytes().all(|byte| byte.is_ascii_digit()) }
async fn verification(state: &ApiState, user: &User, email: &str, code: &str, identifier: &str) -> Result<String, Error> {
	let now = Utc::now().naive_utc();
	let row = sqlx::query!("SELECT id, value FROM verifications WHERE identifier = $1 AND expires_at > $2 ORDER BY created_at DESC LIMIT 1",identifier,now).fetch_optional(&state.database).await.map_err(|_| Error::InvalidOtp)?.ok_or(Error::InvalidOtp)?;
	if row.value.as_bytes().ct_eq(state.auth.otp_hash(&user.id,email,code).as_bytes()).unwrap_u8() != 1 { return Err(Error::InvalidOtp); }
	Ok(row.id)
}
async fn consume(tx: &mut Transaction<'_,Postgres>, id: &str, identifier: &str) -> Result<(),Error> {
	let now = Utc::now().naive_utc();
	if sqlx::query!("DELETE FROM verifications WHERE id = $1 AND identifier = $2 AND expires_at > $3",id,identifier,now).execute(&mut **tx).await?.rows_affected() != 1 { return Err(Error::InvalidOtp); }
	Ok(())
}
async fn set_password(tx: &mut Transaction<'_,Postgres>, user: &str, password: &str) -> Result<(),Error> {
	let updated = sqlx::query!("UPDATE accounts SET password = $2, updated_at = NOW() WHERE user_id = $1 AND provider_id = 'credential'",user,password).execute(&mut **tx).await?.rows_affected();
	if updated == 0 { insert_credential(tx,&uuid::Uuid::new_v4().to_string(),user,password).await?; }
	Ok(())
}
async fn verify_account(state: &ApiState, email: &str, code: &str, purpose: &str, password: &str) -> Result<User,Error> {
	let email = normalize_email(email);
	if email.is_empty() || !valid_code(code) { return Err(Error::InvalidOtp); }
	let password = if password.is_empty() { String::new() } else { hash(password).await? };
	let user = user_by_email(state,&email).await.map_err(|_| Error::InvalidOtp)?.ok_or(Error::InvalidOtp)?;
	let identifier = format!("{purpose}-otp-{email}");
	let id = verification(state,&user,&email,code,&identifier).await?;
	let mut tx = state.database.begin().await?;
	consume(&mut tx,&id,&identifier).await?;
	sqlx::query!("UPDATE users SET email_verified = true, updated_at = NOW() WHERE id = $1",user.id).execute(&mut *tx).await?;
	if !password.is_empty() { set_password(&mut tx,&user.id,&password).await?; }
	// Read before commit so the returned record describes this transaction.
	let row = sqlx::query_as!(DbUser,"SELECT id, name, email, email_verified, image, balance_millis::double precision / 1000 AS \"slide_tokens!\", landing_page, created_at, updated_at FROM users WHERE id = $1",user.id).fetch_one(&mut *tx).await?;
	tx.commit().await?;
	Ok(row.into())
}
async fn session_reply(state: &ApiState, user: User, persistent: bool, verified: bool) -> Response {
	let current = match user_by_id(state,&user.id).await { Ok(value) => value, Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR,"Unable to create session") };
	let now = Utc::now();
	let Some(token) = state.auth.sign_in_token(&user.id,&current.email,now.timestamp()) else { return error(StatusCode::INTERNAL_SERVER_ERROR,"Unable to create session"); };
	let cookie = state.auth.sign_in_cookie(&token,persistent,now + chrono::Duration::days(7));
	let body = if verified { json!({"status":true,"token":token,"user":user}) } else { json!({"token":token,"user":user}) };
	([("set-cookie",cookie)],response(body)).into_response()
}
async fn verify_email(State(state): State<ApiState>, body: Body) -> Response {
	let input = match input::<2>(body).await { Ok(value) => value, Err(reply) => return reply };
	match verify_account(&state,input.text("email"),input.text("otp"),"email-verification","").await { Ok(user) => session_reply(&state,user,true,true).await, Err(error) => error.response() }
}
async fn sign_in_otp(State(state): State<ApiState>, body: Body) -> Response {
	let input = match input::<4>(body).await { Ok(value) => value, Err(reply) => return reply };
	let password = input.text("password");
	if !password.is_empty() && password.len() < 8 { return error(StatusCode::BAD_REQUEST,"password must be at least 8 characters"); }
	match verify_account(&state,input.text("email"),input.text("otp"),"sign-in",password).await { Ok(user) => session_reply(&state,user,input.remember.unwrap_or(true),false).await, Err(error) => error.response() }
}
async fn reset_password(State(state): State<ApiState>, body: Body) -> Response {
	let input = match input::<3>(body).await { Ok(value) => value, Err(reply) => return reply };
	let result = async {
		let email = normalize_email(input.text("email")); let code = input.text("otp"); let password = input.text("password");
		if email.is_empty() || !valid_code(code) || password.len() < 8 { return Err(Error::InvalidOtp); }
		let user = user_by_email(&state,&email).await.map_err(|_| Error::InvalidOtp)?.ok_or(Error::InvalidOtp)?;
		let identifier = format!("forget-password-otp-{email}"); let id = verification(&state,&user,&email,code,&identifier).await?;
		let password = hash(password).await?; let mut tx = state.database.begin().await?;
		consume(&mut tx,&id,&identifier).await?; set_password(&mut tx,&user.id,&password).await?; tx.commit().await?; Ok::<_,Error>(())
	}.await;
	match result { Ok(()) => response(json!({"success":true})), Err(error) => error.response() }
}
async fn update_profile(State(state): State<ApiState>, Extension(mailer): Extension<Arc<Mailer>>, headers: HeaderMap, body: Body) -> Response {
	let Some((_,user)) = authenticate(&state,&headers).await else { return error(StatusCode::UNAUTHORIZED,"Unauthorized"); };
	let input = match input::<5>(body).await { Ok(value) => value, Err(reply) => return reply };
	let name = input.pointer("name"); let email = input.pointer("email"); let password = input.pointer("newpassword"); let landing = input.pointer("landingpage");
	if password.is_some() && (name.is_some() || email.is_some() || landing.is_some()) { return error(StatusCode::BAD_REQUEST,"Password changes cannot be combined with profile updates"); }
	if let Some(password) = password {
		let current = input.text("currentpassword");
		if current.is_empty() || password.is_empty() { return error(StatusCode::BAD_REQUEST,"Current password and new password are required"); }
		let result = async {
			if password.len() < 8 { return Err(Error::Credentials); }
			let (id,old) = credentials(&state,&user.id).await.map_err(|_| Error::Credentials)?;
			if !super::password::verify(old,current.to_owned()).await { return Err(Error::Credentials); }
			let password = hash(password).await?;
			sqlx::query!("UPDATE accounts SET password = $2, updated_at = NOW() WHERE id = $1",id,password).execute(&state.database).await?; Ok::<_,Error>(())
		}.await;
		return match result { Ok(()) => response(json!({"success":true})), Err(_) => error(StatusCode::BAD_REQUEST,"Current password is incorrect") };
	}
	if let Some(email) = email {
		if name.is_some() { return error(StatusCode::BAD_REQUEST,"Email changes cannot be combined with name updates"); }
		let email = normalize_email(email);
		let result = async {
			if email.is_empty() { return Err(Error::Message("enter a valid email address".into())); }
			let (_,old) = credentials(&state,&user.id).await.map_err(|_| Error::Credentials)?;
			if !super::password::verify(old,input.text("currentpassword").to_owned()).await { return Err(Error::Credentials); }
			if let Some(existing) = user_by_email(&state,&email).await? { if existing.id != user.id { return Err(Error::EmailInUse); } }
			let identifier = format!("email-change-otp-{}-{email}",user.id); let prefix = format!("email-change-otp-{}-",user.id);
			replace_verification(&state,&user,&email,&identifier,&prefix,"email-verification",&mailer).await
		}.await;
		return match result { Ok(()) => response(json!({"user":user,"pending_email":email,"verification_required":true})), Err(error) => error.response() };
	}
	let result = async {
		if let Some(landing) = landing {
			if name.is_some() { return Err(Error::Message("Landing page changes cannot be combined with name or email updates".into())); }
			let landing = landing.trim(); if !["generate","presentations","landing"].contains(&landing) { return Err(Error::Message("landing page must be generate, presentations, or landing".into())); }
			sqlx::query!("UPDATE users SET landing_page = $2, updated_at = NOW() WHERE id = $1",user.id,landing).execute(&state.database).await?;
		} else if let Some(name) = name {
			let name = name.trim(); if name.is_empty() || name.len() > 100 { return Err(Error::Message("name must be between 1 and 100 characters".into())); }
			sqlx::query!("UPDATE users SET name = $2, updated_at = NOW() WHERE id = $1",user.id,name).execute(&state.database).await?;
		} else { return Err(Error::Message("Nothing to update".into())); }
		user_by_id(&state,&user.id).await
	}.await;
	match result { Ok(user) => response(json!({"user":user})), Err(error) => error.response() }
}
async fn verify_change(State(state): State<ApiState>, headers: HeaderMap, body: Body) -> Response {
	let Some((_,user)) = authenticate(&state,&headers).await else { return error(StatusCode::UNAUTHORIZED,"Unauthorized"); };
	let input = match input::<7>(body).await { Ok(value) => value, Err(reply) => return reply };
	let result = async {
		let email = normalize_email(input.text("email")); let code = input.text("otp");
		if email.is_empty() || !valid_code(code) { return Err(Error::InvalidOtp); }
		let identifier = format!("email-change-otp-{}-{email}",user.id); let id = verification(&state,&user,&email,code,&identifier).await?;
		let mut tx = state.database.begin().await?;
		let prefix = format!("email-change-otp-{}",user.id);
		sqlx::query!("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",prefix).execute(&mut *tx).await?;
		let previous = sqlx::query!("SELECT email FROM users WHERE id = $1",user.id).fetch_one(&mut *tx).await?.email;
		consume(&mut tx,&id,&identifier).await?;
		sqlx::query!("UPDATE users SET email = $2, email_verified = true, updated_at = NOW() WHERE id = $1",user.id,email).execute(&mut *tx).await?;
		let identifiers: Vec<String> = [previous,email].iter().flat_map(|email| ["email-verification","sign-in","forget-password"].map(|purpose| format!("{purpose}-otp-{email}"))).collect();
		sqlx::query!("DELETE FROM verifications WHERE identifier = ANY($1)",&identifiers).execute(&mut *tx).await?;
		let row = sqlx::query_as!(DbUser,"SELECT id, name, email, email_verified, image, balance_millis::double precision / 1000 AS \"slide_tokens!\", landing_page, created_at, updated_at FROM users WHERE id = $1",user.id).fetch_one(&mut *tx).await?;
		tx.commit().await?; Ok::<User,Error>(row.into())
	}.await;
	match result { Ok(user) => response(json!({"user":user})), Err(error) => error.response() }
}
