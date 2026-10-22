//! Bounded decoding and area averaging, preserving the original normalization limits.
use image::{ImageEncoder, ImageFormat, ImageReader};
use std::{
	io::Cursor,
	sync::{Arc, OnceLock},
};
use tokio::sync::Semaphore;
const DECODE_BUDGET: usize = 192 << 20;
#[derive(Debug)]
pub(crate) enum Error {
	Unsupported,
	Encoding(String),
}
impl std::fmt::Display for Error {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::Unsupported => formatter.write_str("unsupported or oversized image"),
			Self::Encoding(message) => formatter.write_str(message),
		}
	}
}
pub(crate) struct Normalized {
	pub bytes: Vec<u8>,
	pub mime: &'static str,
	pub width: u32,
	pub height: u32,
}

pub(crate) async fn normalize(data: Vec<u8>) -> Result<Normalized, Error> {
	if data.is_empty() || data.len() > 15 << 20 {
		return Err(Error::Unsupported);
	}
	let reader = ImageReader::new(Cursor::new(&data))
		.with_guessed_format()
		.map_err(|_| Error::Unsupported)?;
	let format = reader.format().ok_or(Error::Unsupported)?;
	if !matches!(
		format,
		ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP
	) {
		return Err(Error::Unsupported);
	}
	let (width, height) = reader.into_dimensions().map_err(|_| Error::Unsupported)?;
	if width == 0
		|| height == 0
		|| width > 12000
		|| height > 12000
		|| u64::from(width) * u64::from(height) > 50_000_000
	{
		return Err(Error::Unsupported);
	}
	let (dw, dh) = stored_size(width, height);
	let cost = decode_cost(&data, format, width, height)
		.max(u64::from(width) * u64::from(height) * 8)
		+ u64::from(dw) * u64::from(dh) * 8;
	if cost > DECODE_BUDGET as u64 {
		return Err(Error::Unsupported);
	}
	static BUDGET: OnceLock<Arc<Semaphore>> = OnceLock::new();
	let permit = BUDGET
		.get_or_init(|| Arc::new(Semaphore::new(DECODE_BUDGET)))
		.clone()
		.acquire_many_owned(cost as u32)
		.await
		.expect("decode semaphore remains open");
	tokio::task::spawn_blocking(move || {
		let _permit = permit;
		decode(data, format)
	})
	.await
	.map_err(|error| Error::Encoding(error.to_string()))?
}
fn stored_size(width: u32, height: u32) -> (u32, u32) {
	if width > 2400 {
		(
			2400,
			(u64::from(height) * 2400 / u64::from(width)).max(1) as u32,
		)
	} else {
		(width, height)
	}
}
fn decode(data: Vec<u8>, format: ImageFormat) -> Result<Normalized, Error> {
	let decoded =
		image::load_from_memory_with_format(&data, format).map_err(|_| Error::Unsupported)?;
	let rgba = decoded.into_rgba8();
	let rgba = if format == ImageFormat::Gif {
		if let Some((left, top, width, height)) = gif_frame(&data) {
			if left + width <= rgba.width() && top + height <= rgba.height() {
				image::imageops::crop_imm(&rgba, left, top, width, height).to_image()
			} else {
				return Err(Error::Unsupported);
			}
		} else {
			rgba
		}
	} else {
		rgba
	};
	let opaque = rgba.pixels().all(|pixel| pixel.0[3] == 255);
	let (source_width, source_height) = (rgba.width(), rgba.height());
	let (width, height) = stored_size(rgba.width(), rgba.height());
	let mut premultiplied = rgba.into_raw();
	for pixel in premultiplied.chunks_exact_mut(4) {
		let alpha = u32::from(pixel[3]);
		for channel in &mut pixel[..3] {
			*channel = (u32::from(*channel) * alpha / 255) as u8;
		}
	}
	let mut pixels = shrink(&premultiplied, source_width, source_height, width, height);
	let mut bytes = Vec::new();
	let mime = if opaque {
		let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
		for pixel in pixels.chunks_exact(4) {
			rgb.extend_from_slice(&pixel[..3]);
		}
		image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)
			.encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
			.map_err(|error| Error::Encoding(error.to_string()))?;
		"image/jpeg"
	} else {
		// The resampler stores premultiplied RGBA, as Go image.RGBA does.
		// PNG carries straight alpha, so undo that representation at the encoder.
		for pixel in pixels.chunks_exact_mut(4) {
			let alpha = u32::from(pixel[3]);
			if alpha > 0 && alpha < 255 {
				for channel in &mut pixel[..3] {
					*channel = (u32::from(*channel) * 255 / alpha).min(255) as u8;
				}
			}
		}
		image::codecs::png::PngEncoder::new_with_quality(
			&mut bytes,
			image::codecs::png::CompressionType::Best,
			image::codecs::png::FilterType::Adaptive,
		)
		.write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
		.map_err(|error| Error::Encoding(error.to_string()))?;
		"image/png"
	};
	Ok(Normalized {
		bytes,
		mime,
		width,
		height,
	})
}
#[derive(Clone, Copy)]
struct Span {
	index: usize,
	first: f32,
	second: f32,
}
fn spans(size: u32, out: u32) -> Vec<Span> {
	let scale = f64::from(out) / f64::from(size);
	(0..size)
		.map(|at| {
			let start = f64::from(at) * scale;
			let end = f64::from(at + 1) * scale;
			let index = (start as usize).min(out as usize - 1);
			let boundary = (index + 1) as f64;
			if end > boundary && index + 1 < (out as usize) {
				Span {
					index,
					first: (boundary - start) as f32,
					second: (end - boundary) as f32,
				}
			} else {
				Span {
					index,
					first: (end - start) as f32,
					second: 0.0,
				}
			}
		})
		.collect()
}
fn shrink(source: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
	if sw == dw && sh == dh {
		return source.to_vec();
	}
	let columns = spans(sw, dw);
	let rows = spans(sh, dh);
	let mut line = vec![0_f32; dw as usize * 4];
	let mut current = line.clone();
	let mut next = line.clone();
	let mut output = vec![0_u8; dw as usize * dh as usize * 4];
	let mut row = 0;
	for y in 0..sh as usize {
		line.fill(0.0);
		for (x, span) in columns.iter().enumerate() {
			for channel in 0..4 {
				let value = f32::from(source[(y * sw as usize + x) * 4 + channel]);
				line[span.index * 4 + channel] += value * span.first;
				if span.second > 0.0 {
					line[span.index * 4 + 4 + channel] += value * span.second;
				}
			}
		}
		let span = rows[y];
		for (index, value) in line.iter().enumerate() {
			current[index] += value * span.first;
			if span.second > 0.0 {
				next[index] += value * span.second;
			}
		}
		if y == sh as usize - 1 || rows[y + 1].index != row {
			for (index, value) in current.iter().enumerate() {
				output[row * dw as usize * 4 + index] = (value + 0.5).clamp(0.0, 255.0) as u8;
			}
			std::mem::swap(&mut current, &mut next);
			next.fill(0.0);
			row += 1;
		}
	}
	output
}
fn decode_cost(data: &[u8], format: ImageFormat, width: u32, height: u32) -> u64 {
	let mut per_pixel: f64 = match format {
		ImageFormat::Jpeg => {
			let (planes, progressive) = jpeg_layout(data);
			planes
				+ if progressive { planes * 4.0 } else { 0.0 }
				+ if planes > 3.0 { 4.0 } else { 0.0 }
		}
		ImageFormat::Png => {
			let depth = data.get(24).copied().unwrap_or(8);
			let color = data.get(25).copied().unwrap_or(6);
			let mut cost = match (color, depth) {
				(3, _) | (0, 8) => 1.0,
				(0, 16) => 2.0,
				(_, 16) => 8.0,
				_ => 4.0,
			};
			if data.get(28) == Some(&1) {
				cost *= 1.5;
			}
			cost
		}
		ImageFormat::Gif => 1.0,
		ImageFormat::WebP => {
			if data.get(12..16) == Some(b"VP8 ") {
				3.0
			} else {
				8.0
			}
		}
		_ => 8.0,
	};
	if !per_pixel.is_finite() {
		per_pixel = 20.0;
	}
	(f64::from(width) * f64::from(height) * per_pixel * 1.1) as u64 + u64::from(width) * 16 * 4
}
fn jpeg_layout(data: &[u8]) -> (f64, bool) {
	let mut at = 2;
	while at + 4 <= data.len() && data[at] == 255 {
		let marker = data[at + 1];
		if marker == 255 {
			at += 1;
			continue;
		}
		let length = usize::from(data[at + 2]) * 256 + usize::from(data[at + 3]);
		let end = at + 2 + length;
		if length < 2 || end > data.len() {
			break;
		}
		if (0xc0..=0xc2).contains(&marker) {
			let frame = &data[at + 4..end];
			if frame.len() < 6 {
				break;
			}
			let count = usize::from(frame[5]);
			if count < 1 || frame.len() < 6 + 3 * count {
				break;
			}
			let (mut widest, mut tallest) = (1, 1);
			for component in 0..count {
				let sampling = frame[7 + 3 * component];
				widest = widest.max(sampling >> 4);
				tallest = tallest.max(sampling & 15);
			}
			let mut planes = 0.0;
			for component in 0..count {
				let sampling = frame[7 + 3 * component];
				planes +=
					f64::from((sampling >> 4) * (sampling & 15)) / f64::from(widest * tallest);
			}
			return (planes, marker == 0xc2);
		}
		at = end;
	}
	(4.0, true)
}
fn gif_frame(data: &[u8]) -> Option<(u32, u32, u32, u32)> {
	if data.len() < 13 {
		return None;
	}
	let mut at = 13;
	if data[10] & 0x80 != 0 {
		at += 3 * (1_usize << ((data[10] & 7) + 1));
	}
	loop {
		match *data.get(at)? {
			0x2c => {
				let value = |index| {
					Some(u32::from(u16::from_le_bytes([
						*data.get(at + index)?,
						*data.get(at + index + 1)?,
					])))
				};
				return Some((value(1)?, value(3)?, value(5)?, value(7)?));
			}
			0x21 => {
				at += 2;
				loop {
					let length = usize::from(*data.get(at)?);
					at += 1;
					if length == 0 {
						break;
					}
					at += length;
				}
			}
			_ => return None,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn area_average_matches_premultiplied_rounding() {
		assert_eq!(
			shrink(&[255, 0, 0, 255, 0, 0, 255, 255], 2, 1, 1, 1),
			[128, 0, 128, 255]
		);
		assert_eq!(stored_size(4800, 2400), (2400, 1200));
		assert_eq!(stored_size(3000, 1), (2400, 1));
	}
	#[test]
	fn progressive_headers_reserve_coefficient_memory() {
		let bytes = [
			255, 216, 255, 194, 0, 17, 8, 0, 8, 0, 8, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1,
		];
		assert_eq!(jpeg_layout(&bytes), (1.5, true));
	}
}
