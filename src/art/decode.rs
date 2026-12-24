//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::io::Cursor;

use anyhow::{Context, Result, bail, ensure};
use png::{BitDepth, ColorType, Transformations};
use zune_jpeg::{
	JpegDecoder,
	zune_core::{bytestream::ZCursor, options::DecoderOptions},
};

use super::{Pixels, Rgb};

// PNG Specification §5.2, PNG signature.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

// ITU-T T.81 §B.1.1.3, Marker assignments. A JPEG file starts with the
// start of image marker.
const JPEG: &[u8] = b"\xff\xd8";

// The most pixels a cover may have on a side. A file's header can claim far
// more than any cover has, and the decoded picture is a buffer of three or
// four bytes to a pixel, so a header alone could ask for gigabytes. Each
// decoder below reads the size from the header and refuses a larger one
// before it makes that buffer.
const SIDE: usize = 4096;

/// Turns the bytes of a PNG or a JPEG file into pixels. The file's first
/// bytes say which it is, because a tag's MIME type can be wrong or empty.
/// Anything else is an error, and so is a file that won't decode or one
/// wider or taller than 4096 pixels.
pub fn decode(bytes: &[u8]) -> Result<Pixels> {
	if bytes.starts_with(PNG) {
		png(bytes)
	} else if bytes.starts_with(JPEG) {
		jpeg(bytes)
	} else {
		bail!("neither a PNG nor a JPEG")
	}
}

// A see-through pixel is drawn over black, so each channel keeps the share
// its alpha gives it. The terminal's own background can't show through a
// cell, because a cell's colors are whole.
fn matte(color: Rgb, alpha: u8) -> Rgb {
	color.map(|channel| ((u16::from(channel) * u16::from(alpha) + 127) / 255) as u8)
}

fn png(bytes: &[u8]) -> Result<Pixels> {
	let mut decoder = png::Decoder::new(Cursor::new(bytes));
	// PNG Specification §11.2.1, IHDR Image header. It is the first chunk,
	// and it holds the size.
	let header = decoder.read_header_info()?;
	let most = header.width.max(header.height);
	ensure!(
		most as usize <= SIDE,
		"PNG larger than {SIDE} pixels a side"
	);
	// Every PNG comes out with 8 bits to a channel, a palette as its
	// colors, and a transparent color as alpha.
	decoder.set_transformations(Transformations::normalize_to_color8());
	let mut reader = decoder.read_info()?;
	let size = reader.output_buffer_size().context("PNG too large")?;
	let mut buf = vec![0; size];
	let info = reader.next_frame(&mut buf)?;
	ensure!(info.bit_depth == BitDepth::Eight, "PNG not 8 bits deep");
	let pixels = buf[..info.buffer_size()].chunks_exact(info.color_type.samples());
	let data = match info.color_type {
		ColorType::Grayscale => pixels.map(|p| [p[0]; 3]).collect(),
		ColorType::GrayscaleAlpha => pixels.map(|p| matte([p[0]; 3], p[1])).collect(),
		ColorType::Rgb => pixels.map(|p| [p[0], p[1], p[2]]).collect(),
		ColorType::Rgba => pixels.map(|p| matte([p[0], p[1], p[2]], p[3])).collect(),
		ColorType::Indexed => bail!("PNG palette not expanded"),
	};
	Pixels::new(info.width as usize, info.height as usize, data).context("PNG size is off")
}

// The decoder hands back RGB whatever the file holds, a gray picture
// included. It checks the size against its limits when it reads the frame
// header, ITU-T T.81 §B.2.2, Frame header syntax, and that comes before
// it makes any buffer for the pixels.
fn jpeg(bytes: &[u8]) -> Result<Pixels> {
	let limits = DecoderOptions::default()
		.set_max_width(SIDE)
		.set_max_height(SIDE);
	let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), limits);
	let buf = decoder.decode()?;
	let (width, height) = decoder.dimensions().context("JPEG has no size")?;
	let data = buf.as_chunks().0.to_vec();
	Pixels::new(width, height, data).context("JPEG size is off")
}
