use serde::{Deserialize, Serialize};
use std::time::Duration;

pub struct Stock {
	base: String,
	key: String,
	client: reqwest::Client,
}
#[derive(Debug)]
pub enum Error {
	NotFound,
	Unavailable,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Photo {
	pub provider: String,
	pub id: String,
	pub width: i64,
	pub height: i64,
	pub page_url: String,
	pub photographer: String,
	pub photographer_url: String,
	pub alt: String,
	pub thumbnail: String,
	#[serde(skip)]
	pub license: String,
	#[serde(skip)]
	pub hotlink: String,
	#[serde(skip)]
	track: String,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPhoto {
	id: String,
	width: i64,
	height: i64,
	description: String,
	alt_description: String,
	urls: Urls,
	links: Links,
	user: User,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Urls {
	raw: String,
	small: String,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Links {
	html: String,
	download_location: String,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct User {
	name: String,
	links: Links,
}
impl RawPhoto {
	fn photo(self) -> Photo {
		let alt = if self.alt_description.trim().is_empty() {
			self.description.trim().to_owned()
		} else {
			self.alt_description.trim().to_owned()
		};
		Photo {
			provider: "unsplash".into(),
			id: self.id,
			width: self.width,
			height: self.height,
			page_url: referral(&self.links.html),
			photographer: self.user.name,
			photographer_url: referral(&self.user.links.html),
			alt,
			thumbnail: self.urls.small,
			license: "Unsplash License".into(),
			hotlink: sized(&self.urls.raw),
			track: self.links.download_location,
		}
	}
}
fn referral(link: &str) -> String {
	if link.is_empty() {
		return String::new();
	}
	format!(
		"{link}{}utm_source=slidesage&utm_medium=referral",
		if link.contains('?') { '&' } else { '?' }
	)
}
fn sized(raw: &str) -> String {
	// Go url.Parse accepts relative links; those remain relative and later fail
	// the remote-asset host check rather than becoming arbitrary downloads.
	if raw.is_empty() {
		return String::new();
	}
	let Ok(mut target) = reqwest::Url::parse(raw) else {
		return String::new();
	};
	let mut query = std::collections::BTreeMap::<String, Vec<String>>::new();
	for (key, value) in target.query_pairs() {
		query
			.entry(key.into_owned())
			.or_default()
			.push(value.into_owned());
	}
	for (key, value) in [("w", "2400"), ("fit", "max"), ("fm", "jpg"), ("q", "80")] {
		query.insert(key.into(), vec![value.into()]);
	}
	target.set_query(None);
	{
		let mut pairs = target.query_pairs_mut();
		for (key, values) in query {
			for value in values {
				pairs.append_pair(&key, &value);
			}
		}
	}
	target.to_string()
}
fn allowed(target: &reqwest::Url, base: &str) -> bool {
	let api = reqwest::Url::parse(base).ok();
	let api_host = api.as_ref().map(host);
	let target_host = host(target);
	(api_host.as_ref() == Some(&target_host) || target_host == "images.unsplash.com")
		&& (target.scheme() == "https"
			|| target.scheme() == "http" && target.host_str() == Some("127.0.0.1"))
}
fn host(url: &reqwest::Url) -> String {
	match url.port() {
		Some(port) => format!("{}:{port}", url.host_str().unwrap_or_default()),
		None => url.host_str().unwrap_or_default().to_owned(),
	}
}
impl Stock {
	pub fn from_env() -> Option<Self> {
		let key = std::env::var("UNSPLASH_ACCESS_KEY").unwrap_or_default();
		if key.trim().is_empty() {
			return None;
		}
		let base = std::env::var("UNSPLASH_API_BASE").unwrap_or_default();
		Some(Self::new(
			key.trim(),
			if base.trim().is_empty() {
				"https://api.unsplash.com"
			} else {
				base.trim()
			},
		))
	}
	pub fn new(key: &str, base: &str) -> Self {
		let base = base.trim_end_matches('/').to_owned();
		let redirects = base.clone();
		let client = reqwest::Client::builder()
			.timeout(Duration::from_secs(20))
			.redirect(reqwest::redirect::Policy::custom(move |attempt| {
				if attempt.previous().len() >= 3 || !allowed(attempt.url(), &redirects) {
					attempt.error("photo redirect is not allowed")
				} else {
					attempt.follow()
				}
			}))
			.build()
			.expect("stock HTTP client");
		Self {
			base,
			key: key.to_owned(),
			client,
		}
	}
	async fn get(&self, target: &str, read: bool) -> Result<Vec<u8>, Error> {
		let target = reqwest::Url::parse(target).map_err(|_| Error::Unavailable)?;
		if !allowed(&target, &self.base) {
			return Err(Error::Unavailable);
		}
		let mut response = self
			.client
			.get(target)
			.header("Authorization", format!("Client-ID {}", self.key))
			.header("Accept-Version", "v1")
			.send()
			.await
			.map_err(|_| Error::Unavailable)?;
		if response.status().as_u16() == 404 {
			return Err(Error::NotFound);
		}
		if response.status().as_u16() != 200 {
			return Err(Error::Unavailable);
		}
		if !read {
			return Ok(Vec::new());
		}
		let mut raw = Vec::new();
		while let Some(chunk) = response.chunk().await.map_err(|_| Error::Unavailable)? {
			raw.extend_from_slice(&chunk[..chunk.len().min((1 << 20) - raw.len())]);
			if raw.len() == 1 << 20 {
				break;
			}
		}
		Ok(raw)
	}
	fn decode<T: serde::de::DeserializeOwned>(raw: &[u8]) -> Result<T, Error> {
		let text = crate::http::json::replace_lone_surrogates(&String::from_utf8_lossy(raw));
		let mut decoder = serde_json::Deserializer::from_str(&text);
		T::deserialize(&mut decoder).map_err(|_| Error::Unavailable)
	}
	pub(super) async fn search(&self, query: &str) -> Result<Vec<Photo>, Error> {
		let mut target = reqwest::Url::parse(&format!("{}/search/photos", self.base))
			.map_err(|_| Error::Unavailable)?;
		target
			.query_pairs_mut()
			.append_pair("content_filter", "high")
			.append_pair("orientation", "landscape")
			.append_pair("per_page", "24")
			.append_pair("query", query);
		#[derive(Deserialize)]
		struct Results {
			#[serde(default)]
			results: Vec<RawPhoto>,
		}
		let output: Results = Self::decode(&self.get(target.as_str(), true).await?)?;
		Ok(output.results.into_iter().map(RawPhoto::photo).collect())
	}
	pub(super) async fn photo(&self, id: &str) -> Result<Photo, Error> {
		if id.is_empty()
			|| id.len() > 64
			|| !id
				.bytes()
				.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
		{
			return Err(Error::NotFound);
		}
		let photo: RawPhoto = Self::decode(
			&self
				.get(&format!("{}/photos/{id}", self.base), true)
				.await?,
		)?;
		if photo.id != id {
			return Err(Error::NotFound);
		}
		Ok(photo.photo())
	}
	pub(super) async fn use_photo(&self, photo: &Photo) -> Result<(), Error> {
		if photo.track.is_empty() {
			return Err(Error::Unavailable);
		}
		self.get(&photo.track, false).await?;
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn host_restrictions_preserve_private_provider_keys() {
		for target in [
			"https://images.unsplash.com/photo-a",
			"http://127.0.0.1:1234/photos/a",
			"https://api.unsplash.com/photos/a",
		] {
			let base = if target.contains("127.0.0.1") {
				"http://127.0.0.1:1234"
			} else {
				"https://api.unsplash.com"
			};
			assert!(allowed(&reqwest::Url::parse(target).unwrap(), base));
		}
		for target in [
			"http://images.unsplash.com/a",
			"https://evil.invalid/a",
			"http://localhost:1234/a",
			"https://images.unsplash.com:1234/a",
		] {
			assert!(!allowed(
				&reqwest::Url::parse(target).unwrap(),
				"https://api.unsplash.com"
			));
		}
	}
}
