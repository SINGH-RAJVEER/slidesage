//! Google and GitHub OAuth keep the existing signed state and account-linking rules.

use std::{sync::Arc, time::Duration};
use axum::{Extension, Router, body::Body, extract::{Path, Query, State}, http::StatusCode, response::{IntoResponse, Response}, routing::{get,post}};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use super::{accounts::{Error,error,input,user_by_id}, http::response, sign_in::normalize_email};
use crate::http::ApiState;

#[derive(Clone)]
pub struct OAuth {
	client: reqwest::Client,
	base_url: String,
	trusted_origins: Vec<String>,
	google: (String,String),
	github: (String,String),
	/// Constructor-injected provider URLs permit local transport fixtures.
	pub google_token: String,
	pub google_profile: String,
	pub github_token: String,
	pub github_profile: String,
	pub github_emails: String,
}
impl OAuth {
	pub fn from_env() -> Self {
		let credentials = |provider: &str| (std::env::var(format!("{provider}_CLIENT_ID")).unwrap_or_default().trim().to_owned(),std::env::var(format!("{provider}_CLIENT_SECRET")).unwrap_or_default().trim().to_owned());
		Self { client:reqwest::Client::builder().timeout(Duration::from_secs(15)).build().expect("valid OAuth HTTP client"),base_url:super::avatar::base_url(),trusted_origins:std::env::var("CORS_ORIGINS").unwrap_or_default().split(',').map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned).collect(),google:credentials("GOOGLE"),github:credentials("GITHUB"),google_token:"https://oauth2.googleapis.com/token".into(),google_profile:"https://openidconnect.googleapis.com/v1/userinfo".into(),github_token:"https://github.com/login/oauth/access_token".into(),github_profile:"https://api.github.com/user".into(),github_emails:"https://api.github.com/user/emails".into() }
	}
	pub fn with_config(mut self, base_url: String, trusted_origins: Vec<String>, google: (String,String), github: (String,String)) -> Self { self.base_url = base_url; self.trusted_origins = trusted_origins; self.google = google; self.github = github; self }
	fn credentials(&self, provider: &str) -> &(String,String) { if provider == "google" { &self.google } else { &self.github } }
	fn safe_callback(&self, value: &str) -> Result<String,&'static str> {
		let value = value.trim();
		let Some((scheme,rest)) = value.split_once("://") else { return Err("callbackURL must be an allowed absolute URL"); };
		let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
		if scheme.is_empty() || authority.is_empty() || value.chars().any(|ch| ch < ' ') || reqwest::Url::parse(value).is_err() { return Err("callbackURL must be an allowed absolute URL"); }
		let host = authority.rsplit('@').next().unwrap_or_default();
		let origin = format!("{scheme}://{host}");
		if !self.trusted_origins.iter().any(|allowed| allowed.trim_end_matches('/') == origin) { return Err("callbackURL origin is not allowed"); }
		Ok(value.into())
	}
}
#[derive(Default,Deserialize,Serialize)]
#[serde(rename_all="camelCase")]
struct OAuthState { #[serde(default)] provider: String, #[serde(default)] callback_url: String, #[serde(default)] expires_at: i64 }
impl super::request::RequestAuth {
	fn encode_oauth_state(&self, value: &OAuthState) -> String {
		let payload = serde_json::to_string(value).expect("OAuth state serializes").replace('&',"\\u0026").replace('<',"\\u003c").replace('>',"\\u003e").replace('\u{2028}',"\\u2028").replace('\u{2029}',"\\u2029");
		let encoded = URL_SAFE_NO_PAD.encode(payload);
		let mut mac = Hmac::<sha2::Sha256>::new_from_slice(self.oauth_secret()).expect("HMAC accepts every key"); mac.update(encoded.as_bytes());
		format!("{encoded}.{}",URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
	}
	fn decode_oauth_state(&self, value: &str) -> Option<OAuthState> {
		let (payload,signature) = value.split_once('.')?;
		let mut mac = Hmac::<sha2::Sha256>::new_from_slice(self.oauth_secret()).ok()?; mac.update(payload.as_bytes());
		mac.verify_slice(&URL_SAFE_NO_PAD.decode(signature).ok()?).ok()?;
		serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
	}
}
pub(super) fn routes(state: ApiState) -> Router<ApiState> { routes_with_oauth(state,OAuth::from_env()) }
pub fn routes_with_oauth(state: ApiState, oauth: OAuth) -> Router<ApiState> {
	Router::new().route("/auth/sign-in/social",post(start)).route_layer(axum::middleware::from_fn_with_state(state,super::sign_in::protect)).route("/auth/callback/{provider}",get(callback)).layer(Extension(Arc::new(oauth)))
}
async fn start(State(state): State<ApiState>, Extension(oauth): Extension<Arc<OAuth>>, body: Body) -> Response {
	let input = match input::<9>(body).await { Ok(value) => value, Err(reply) => return reply };
	let provider = input.text("provider");
	if provider != "google" && provider != "github" { return error(StatusCode::BAD_REQUEST,"Unsupported social provider"); }
	let callback = match oauth.safe_callback(input.text("callbackurl")) { Ok(value) => value, Err(message) => return error(StatusCode::BAD_REQUEST,message) };
	let (id,_) = oauth.credentials(provider); if id.is_empty() { return error(StatusCode::SERVICE_UNAVAILABLE,"Social sign-in is not configured"); }
	let state = state.auth.encode_oauth_state(&OAuthState{provider:provider.into(),callback_url:callback,expires_at:(chrono::Utc::now()+chrono::Duration::minutes(10)).timestamp()});
	let redirect = format!("{}/auth/callback/{provider}",oauth.base_url);
	let mut form = std::collections::BTreeMap::from([("client_id",id.as_str()),("redirect_uri",redirect.as_str()),("state",state.as_str())]);
	let endpoint = if provider == "google" { form.insert("scope","openid email profile"); form.insert("response_type","code"); form.insert("access_type","offline"); "https://accounts.google.com/o/oauth2/v2/auth" } else { form.insert("scope","read:user user:email"); "https://github.com/login/oauth/authorize" };
	let mut url = reqwest::Url::parse(endpoint).unwrap(); url.query_pairs_mut().extend_pairs(form);
	response(json!({"url":url.as_str(),"redirect":true}))
}
#[derive(Default,Deserialize)]
struct Callback { #[serde(default)] state: String, #[serde(default)] code: String }
async fn callback(State(state): State<ApiState>, Extension(oauth): Extension<Arc<OAuth>>, Path(provider): Path<String>, Query(query): Query<Callback>) -> Response {
	let Some(decoded) = state.auth.decode_oauth_state(&query.state).filter(|value| value.provider == provider && chrono::Utc::now().timestamp() <= value.expires_at) else { return error(StatusCode::BAD_REQUEST,"Invalid or expired OAuth state"); };
	if query.code.trim().is_empty() { return error(StatusCode::BAD_REQUEST,"OAuth provider did not return a code"); }
	let profile = match oauth.profile(&provider,query.code.trim()).await { Ok(value) => value, Err(_) => return error(StatusCode::BAD_GATEWAY,"Social sign-in could not be completed") };
	let user = match upsert(&state,&provider,profile).await { Ok(value) => value, Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR,"Social sign-in could not be completed") };
	let current = match user_by_id(&state,&user.id).await { Ok(value) => value, Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR,"Unable to create session") };
	let now = chrono::Utc::now(); let Some(token) = state.auth.sign_in_token(&user.id,&current.email,now.timestamp()) else { return error(StatusCode::INTERNAL_SERVER_ERROR,"Unable to create session"); };
	let cookie = state.auth.sign_in_cookie(&token,true,now+chrono::Duration::days(7));
	let escaped = decoded.callback_url.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&#34;").replace('\'',"&#39;");
	(StatusCode::FOUND,[("set-cookie",cookie),("location",decoded.callback_url),("content-type","text/html; charset=utf-8".into())],format!("<a href=\"{escaped}\">Found</a>.\n\n")).into_response()
}
struct Profile { account: String, name: String, email: String, image: String, access: String, refresh: String }
async fn bounded_json(mut response: reqwest::Response) -> Result<Value,()> {
	if !response.status().is_success() { return Err(()); }
	let mut raw = Vec::new(); while let Some(chunk) = response.chunk().await.map_err(|_| ())? { if raw.len()+chunk.len() > 1 << 20 { return Err(()); } raw.extend_from_slice(&chunk); }
	serde_json::from_slice(&raw).map_err(|_| ())
}
fn text<'a>(value: &'a Value, name: &str) -> &'a str { value[name].as_str().unwrap_or_default() }
impl OAuth {
	async fn profile(&self, provider: &str, code: &str) -> Result<Profile,()> {
		let google = provider == "google"; let (id,secret) = self.credentials(provider); let redirect = format!("{}/auth/callback/{provider}",self.base_url);
		let mut form = vec![("client_id",id.as_str()),("client_secret",secret.as_str()),("code",code),("redirect_uri",redirect.as_str())]; if google { form.push(("grant_type","authorization_code")); }
		let token = bounded_json(self.client.post(if google { &self.google_token } else { &self.github_token }).header("accept","application/json").form(&form).send().await.map_err(|_| ())?).await?;
		let access = text(&token,"access_token"); if access.is_empty() { return Err(()); }
		let value = bounded_json(self.client.get(if google { &self.google_profile } else { &self.github_profile }).bearer_auth(access).header("accept","application/json").send().await.map_err(|_| ())?).await?;
		let (account,name,email,image) = if google {
			if value["email_verified"].as_bool() != Some(true) { return Err(()); }
			(text(&value,"sub").into(),text(&value,"name").into(),normalize_email(text(&value,"email")),text(&value,"picture").into())
		} else {
			let account = match &value["id"] { Value::Number(value) => value.to_string(), Value::String(value) => value.clone(), _ => String::new() };
			let name = if text(&value,"name").is_empty() { text(&value,"login") } else { text(&value,"name") };
			let mut email = normalize_email(text(&value,"email"));
			if email.is_empty() {
				let emails = bounded_json(self.client.get(&self.github_emails).bearer_auth(access).header("accept","application/vnd.github+json").send().await.map_err(|_| ())?).await?;
				let emails = emails.as_array().ok_or(())?;
				let verified = |value: &&Value| value["verified"].as_bool() == Some(true);
				let choice = emails.iter().filter(verified).find(|value| value["primary"].as_bool() == Some(true)).or_else(|| emails.iter().find(verified)).ok_or(())?;
				email = normalize_email(text(choice,"email"));
			}
			(account,name.into(),email,text(&value,"avatar_url").into())
		};
		if account.is_empty() || name.is_empty() || email.is_empty() { return Err(()); }
		Ok(Profile{account,name,email,image,access:access.into(),refresh:text(&token,"refresh_token").into()})
	}
}
async fn upsert(state: &ApiState, provider: &str, profile: Profile) -> Result<super::http::User,Error> {
	let mut tx = state.database.begin().await?;
	let existing = sqlx::query!("SELECT u.id FROM accounts a JOIN users u ON u.id = a.user_id WHERE a.provider_id = $1 AND a.account_id = $2",provider,profile.account).fetch_optional(&mut *tx).await?;
	if let Some(row) = existing {
		sqlx::query!("UPDATE accounts SET access_token = $1, refresh_token = NULLIF($2, ''), updated_at = NOW() WHERE provider_id = $3 AND account_id = $4",profile.access,profile.refresh,provider,profile.account).execute(&mut *tx).await?;
		tx.commit().await?; return user_by_id(state,&row.id).await;
	}
	let existing = sqlx::query!("SELECT id FROM users WHERE email = $1 FOR UPDATE",profile.email).fetch_optional(&mut *tx).await?;
	let user_id = if let Some(row) = existing { row.id } else {
		let id = uuid::Uuid::new_v4().to_string(); let now = chrono::Utc::now().naive_utc(); let image = (!profile.image.is_empty()).then_some(profile.image);
		sqlx::query!("INSERT INTO users (id, name, email, email_verified, image, balance_millis, created_at, updated_at) VALUES ($1,$2,$3,true,$4,50000,$5,$5)",id,profile.name,profile.email,image,now).execute(&mut *tx).await?;
		sqlx::query!("INSERT INTO point_ledger (id, user_id, entry_type, delta_millis, balance_after_millis) VALUES (md5(random()::text || clock_timestamp()::text), $1, 'signup_credit', 50000, 50000)",id).execute(&mut *tx).await?;
		id
	};
	let account = uuid::Uuid::new_v4().to_string();
	sqlx::query!("INSERT INTO accounts (id, user_id, account_id, provider_id, access_token, refresh_token, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,NULLIF($6,''),NOW(),NOW())",account,user_id,profile.account,provider,profile.access,profile.refresh).execute(&mut *tx).await?;
	tx.commit().await?; user_by_id(state,&user_id).await
}
