//! Authenticated BYOK encryption, matching the persisted Go AES-256-GCM format.
use aes_gcm::{
	Aes256Gcm, KeyInit, Nonce,
	aead::{Aead, Payload},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rand::RngCore;

use super::Error;

#[derive(Debug, Clone)]
pub struct Credential {
	pub encrypted_api_key: String,
	pub encryption_iv: String,
	pub encryption_key_version: i32,
	pub key_last_four: String,
}

fn configured_key(requested: i32) -> Result<(i32, Vec<u8>), Error> {
	let version = if requested == 0 {
		let raw = std::env::var("BYOK_ENCRYPTION_KEY_CURRENT_VERSION").unwrap_or_default();
		let raw = if raw.is_empty() { "1" } else { &raw };
		let version = raw.parse::<i32>().map_err(|_| Error::Request)?;
		if version < 1 {
			return Err(Error::Request);
		}
		version
	} else {
		requested
	};
	let name = if version > 1 {
		format!("BYOK_ENCRYPTION_KEY_V{version}")
	} else {
		"BYOK_ENCRYPTION_KEY".to_owned()
	};
	let key = decode(&std::env::var(name).unwrap_or_default())?;
	if key.len() != 32 {
		return Err(Error::Request);
	}
	Ok((version, key))
}

fn decode(input: &str) -> Result<Vec<u8>, Error> {
	// Go's standard base64 decoder ignores CR and LF and accepts unused final bits.
	let config = base64::engine::GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true);
	base64::engine::GeneralPurpose::new(&base64::alphabet::STANDARD, config)
		.decode(input.replace(['\r', '\n'], ""))
		.map_err(|_| Error::Request)
}

fn aad(user: &str, provider: &str, version: i32) -> Vec<u8> {
	format!("slidesage-byok:{user}:{provider}:v{version}").into_bytes()
}

pub fn encrypt(user: &str, provider: &str, key: &str) -> Result<Credential, Error> {
	let (version, secret) = configured_key(0)?;
	let mut iv = [0u8; 12];
	rand::rng().fill_bytes(&mut iv);
	let cipher = Aes256Gcm::new_from_slice(&secret).map_err(|_| Error::Request)?;
	let ciphertext = cipher
		.encrypt(
			Nonce::from_slice(&iv),
			Payload {
				msg: key.as_bytes(),
				aad: &aad(user, provider, version),
			},
		)
		.map_err(|_| Error::Request)?;
	let bytes = key.as_bytes();
	let last = &bytes[bytes.len().saturating_sub(4)..];
	Ok(Credential {
		encrypted_api_key: STANDARD.encode(ciphertext),
		encryption_iv: STANDARD.encode(iv),
		encryption_key_version: version,
		key_last_four: String::from_utf8(last.to_vec()).map_err(|_| Error::Request)?,
	})
}

pub fn decrypt(user: &str, provider: &str, credential: &Credential) -> Result<String, Error> {
	let (_, secret) = configured_key(credential.encryption_key_version)?;
	let iv = decode(&credential.encryption_iv)?;
	if iv.len() != 12 {
		return Err(Error::Request);
	}
	let ciphertext = decode(&credential.encrypted_api_key)?;
	let cipher = Aes256Gcm::new_from_slice(&secret).map_err(|_| Error::Request)?;
	let value = cipher
		.decrypt(
			Nonce::from_slice(&iv),
			Payload {
				msg: &ciphertext,
				aad: &aad(user, provider, credential.encryption_key_version),
			},
		)
		.map_err(|_| Error::Request)?;
	Ok(String::from_utf8_lossy(&value).into_owned())
}
