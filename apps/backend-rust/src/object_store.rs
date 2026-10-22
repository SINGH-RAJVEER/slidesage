//! Reads existing presentation objects from the same local keys as the Go store.

use std::{
	io,
	path::{Path, PathBuf},
};

pub struct FileBlobStore {
	root: PathBuf,
}

impl FileBlobStore {
	pub fn new(root: impl AsRef<Path>) -> io::Result<Self> {
		let root = root.as_ref();
		if root.as_os_str().to_string_lossy().trim().is_empty() {
			return Err(io::Error::new(
				io::ErrorKind::InvalidInput,
				"storage directory is required",
			));
		}
		let root = std::path::absolute(root)?;
		let mut builder = std::fs::DirBuilder::new();
		builder.recursive(true);
		#[cfg(unix)]
		{
			use std::os::unix::fs::DirBuilderExt;
			builder.mode(0o750);
		}
		builder.create(&root)?;
		Ok(Self { root })
	}

	pub async fn open(&self, key: &str) -> io::Result<tokio::fs::File> {
		if !valid_key(key) {
			return Err(io::Error::new(
				io::ErrorKind::InvalidInput,
				"invalid object key",
			));
		}
		tokio::fs::File::open(self.root.join(key)).await
	}

	/// Install a complete content-addressed object without replacing existing bytes.
	pub async fn put_immutable(
		&self,
		key: &str,
		bytes: &[u8],
		size: i64,
		content_type: &str,
		digest: &str,
	) -> io::Result<()> {
		use sha2::{Digest, Sha256};
		use tokio::io::{AsyncReadExt, AsyncWriteExt};
		if !valid_key(key)
			|| size <= 0
			|| content_type.trim().is_empty()
			|| digest.len() != 64
			|| !digest
				.bytes()
				.all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
		{
			return Err(io::Error::new(
				io::ErrorKind::InvalidInput,
				"invalid immutable object write",
			));
		}
		if bytes.len() as i64 != size {
			return Err(io::Error::new(
				io::ErrorKind::InvalidData,
				"object size does not match the declared size",
			));
		}
		if hex::encode(Sha256::digest(bytes)) != digest {
			return Err(io::Error::new(
				io::ErrorKind::InvalidData,
				"object SHA-256 does not match the declared digest",
			));
		}
		let target = self.root.join(key);
		let directory = target.parent().expect("object has a parent");
		let mut builder = tokio::fs::DirBuilder::new();
		builder.recursive(true);
		#[cfg(unix)]
		{
			builder.mode(0o750);
		}
		builder.create(directory).await?;
		let temporary = directory.join(format!(".upload-{}", uuid::Uuid::new_v4()));
		let result = async {
			let mut options = tokio::fs::OpenOptions::new();
			options.write(true).create_new(true);
			#[cfg(unix)]
			{
				options.mode(0o600);
			}
			let mut file = options.open(&temporary).await?;
			file.write_all(bytes).await?;
			file.sync_all().await?;
			drop(file);
			match tokio::fs::hard_link(&temporary, &target).await {
				Ok(()) => Ok(()),
				Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
					let mut file = tokio::fs::File::open(&target).await?;
					if file.metadata().await?.len() != size as u64 {
						return Err(io::Error::new(
							io::ErrorKind::AlreadyExists,
							"immutable object contains different content",
						));
					}
					let mut stored = Vec::with_capacity(bytes.len());
					file.read_to_end(&mut stored).await?;
					if hex::encode(Sha256::digest(&stored)) == digest {
						Ok(())
					} else {
						Err(io::Error::new(
							io::ErrorKind::AlreadyExists,
							"immutable object contains different content",
						))
					}
				}
				Err(error) => Err(error),
			}
		}
		.await;
		let _ = tokio::fs::remove_file(temporary).await;
		result
	}
}

fn valid_key(key: &str) -> bool {
	!key.is_empty()
		&& key.len() <= 1024
		&& !key.contains(['\\', '\r', '\n', '\0'])
		&& key.split('/').all(|part| !matches!(part, "" | "." | ".."))
		&& !key.rsplit('/').next().unwrap_or_default().starts_with('.')
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn reads_existing_objects_and_rejects_unclean_keys() {
		use tokio::io::AsyncReadExt;
		let root = std::env::temp_dir().join(format!("slidesage-objects-{}", uuid::Uuid::new_v4()));
		let store = FileBlobStore::new(&root).unwrap();
		std::fs::create_dir_all(root.join(".cache/assets")).unwrap();
		std::fs::write(root.join(".cache/assets/image"), b"image bytes").unwrap();
		let mut bytes = Vec::new();
		store
			.open(".cache/assets/image")
			.await
			.unwrap()
			.read_to_end(&mut bytes)
			.await
			.unwrap();
		assert_eq!(bytes, b"image bytes");
		assert_eq!(
			store.open("missing").await.unwrap_err().kind(),
			io::ErrorKind::NotFound
		);
		for key in [
			"",
			".",
			"..",
			"../escape",
			"/abs",
			"a//b",
			"a/./b",
			"a/../b",
			"a/",
			"a/.hidden",
			"a\\b",
			"a\r",
			"a\n",
			"a\0",
		] {
			assert_eq!(
				store.open(key).await.unwrap_err().kind(),
				io::ErrorKind::InvalidInput,
				"{key:?}"
			);
		}
		assert!(!valid_key(&"a".repeat(1025)));
		assert!(valid_key(&"a".repeat(1024)));
		std::fs::remove_dir_all(root).unwrap();
	}
}
