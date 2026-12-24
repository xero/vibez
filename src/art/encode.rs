//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use super::{Cell, Rgb, distance, mean};

/// The glyphs of the ASCII style, from the most ink to the least. The last
/// one is a space.
const RAMP: &[u8; 64] = b"@#$%&8BMW*mwqpdbkhaoQ0OZXYUJCLtfjzxnuvcr[]{}1()|/?Il!i><+_~-;,. ";

// The Unicode Standard, Block Elements. The index is a mask of the cell's
// quarters: 1 is the top left, 2 the top right, 4 the bottom left, and 8
// the bottom right.
const QUADRANTS: [char; 16] = [
	' ', '\u{2598}', '\u{259D}', '\u{2580}', '\u{2596}', '\u{258C}', '\u{259E}', '\u{259B}',
	'\u{2597}', '\u{259A}', '\u{2590}', '\u{259C}', '\u{2584}', '\u{2599}', '\u{259F}', '\u{2588}',
];

// The Unicode Standard, Symbols for Legacy Computing Supplement. An octant's
// code point follows its mask, except that these 26 patterns are characters
// from other blocks. Each row is a mask and its character.
const OCTANTS: [(u8, char); 26] = [
	(0x00, ' '),
	(0x01, '\u{1CEA8}'),
	(0x02, '\u{1CEAB}'),
	(0x03, '\u{1FB82}'),
	(0x05, '\u{2598}'),
	(0x0A, '\u{259D}'),
	(0x0F, '\u{2580}'),
	(0x14, '\u{1FBE6}'),
	(0x28, '\u{1FBE7}'),
	(0x3F, '\u{1FB85}'),
	(0x40, '\u{1CEA3}'),
	(0x50, '\u{2596}'),
	(0x55, '\u{258C}'),
	(0x5A, '\u{259E}'),
	(0x5F, '\u{259B}'),
	(0x80, '\u{1CEA0}'),
	(0xA0, '\u{2597}'),
	(0xA5, '\u{259A}'),
	(0xAA, '\u{2590}'),
	(0xAF, '\u{259C}'),
	(0xC0, '\u{2582}'),
	(0xF0, '\u{2584}'),
	(0xF5, '\u{2599}'),
	(0xFA, '\u{259F}'),
	(0xFC, '\u{2586}'),
	(0xFF, '\u{2588}'),
];

// The Unicode Standard, Braille Patterns. The bit of each dot, by the dot's
// row and then its column. The dots are not numbered across and then down.
const DOTS: [[u8; 2]; 4] = [[0, 3], [1, 4], [2, 5], [6, 7]];

// The 8 by 8 threshold map of ordered dithering, as Wikipedia's article
// "Ordered dithering" gives it.
const BAYER: [[u16; 8]; 8] = [
	[0, 32, 8, 40, 2, 34, 10, 42],
	[48, 16, 56, 24, 50, 18, 58, 26],
	[12, 44, 4, 36, 14, 46, 6, 38],
	[60, 28, 52, 20, 62, 30, 54, 22],
	[3, 35, 11, 43, 1, 33, 9, 41],
	[51, 19, 59, 27, 49, 17, 57, 25],
	[15, 47, 7, 39, 13, 45, 5, 37],
	[63, 31, 55, 23, 61, 29, 53, 21],
];

// A color's brightness, from 0 to 255. The weights are the luma weights of
// ITU-R BT.601-7 at two places, 0.3, 0.59, and 0.11, as parts of 256, so
// the sum stays in whole numbers and a gray keeps its own value.
fn luma([r, g, b]: Rgb) -> u8 {
	((77 * u32::from(r) + 151 * u32::from(g) + 28 * u32::from(b)) >> 8) as u8
}

/// A cell of two samples, one over the other. The glyph is always the lower
/// half block, because some fonts draw one of the two half blocks a pixel
/// short, and a mix of them would show it. Two equal samples need no glyph,
/// which also hides the seam a font can leave between the halves.
pub fn half(upper: Rgb, lower: Rgb) -> Cell {
	let (glyph, fg) = if upper == lower {
		(' ', None)
	} else {
		('\u{2584}', Some(lower))
	};
	Cell {
		glyph,
		fg,
		bg: Some(upper),
	}
}

/// The character that fills the quarters in `mask`, where 1 is the top
/// left, 2 the top right, 4 the bottom left, and 8 the bottom right.
pub fn quadrant(mask: u8) -> char {
	QUADRANTS[usize::from(mask & 15)]
}

/// The character that fills the sixths in `mask`. A sixth's bit is its
/// place in the cell, counted across and then down.
// The Unicode Standard, Symbols for Legacy Computing. The sextants run in
// the order of their masks, and the block leaves out the empty cell, the
// full one, and the two columns, which are older characters.
pub fn sextant(mask: u8) -> char {
	let mask = u32::from(mask & 63);
	let glyph = match mask {
		0 => 0x20,
		21 => 0x258C,
		42 => 0x2590,
		63 => 0x2588,
		_ => 0x1FB00 + mask - 1 - u32::from(mask > 21) - u32::from(mask > 42),
	};
	char::from_u32(glyph).unwrap_or(' ')
}

/// The character that fills the eighths in `mask`. An eighth's bit is its
/// place in the cell, counted across and then down.
pub fn octant(mask: u8) -> char {
	let at = OCTANTS.binary_search_by_key(&mask, |row| row.0);
	// A mask that isn't in the table sits past every row below it.
	let glyph = at.map_or_else(
		|below| char::from_u32(0x1CD00 + u32::from(mask) - below as u32),
		|at| Some(OCTANTS[at].1),
	);
	glyph.unwrap_or(' ')
}

/// A cell of four, six, or eight samples in two colors. Every way to split
/// the samples in two is tried, each side takes the mean of its samples,
/// and the split whose samples sit nearest their side's color wins. A split
/// and its opposite draw the same cell, so only the splits that leave the
/// last sample in the background are tried. `glyph` gives the character for
/// the samples in the foreground.
pub fn split(samples: &[Rgb], glyph: fn(u8) -> char) -> Cell {
	let side = |mask: u32, fg: bool| {
		let on = |(i, _): &(usize, &Rgb)| ((mask >> i) & 1 == 1) == fg;
		mean(samples.iter().enumerate().filter(on).map(|(_, c)| *c))
	};
	let mut best: Option<(u32, u32, Option<Rgb>, Option<Rgb>)> = None;
	for mask in 0..1u32 << (samples.len() - 1) {
		let (fg, bg) = (side(mask, true), side(mask, false));
		let off = |(i, c): (usize, &Rgb)| {
			let side = if (mask >> i) & 1 == 1 { fg } else { bg };
			side.map_or(0, |side| distance(*c, side))
		};
		let error = samples.iter().enumerate().map(off).sum();
		if best.is_none_or(|best| error < best.0) {
			best = Some((error, mask, fg, bg));
		}
		if error == 0 {
			break;
		}
	}
	let (_, mask, fg, bg) = best.unwrap_or_default();
	Cell {
		glyph: glyph(mask as u8),
		fg,
		bg,
	}
}

/// A cell of eight samples as dots. A sample lights its dot when it is
/// brighter than the threshold the map holds at its place in the picture,
/// and `x` and `y` are the place of the cell's first sample. The lit dots
/// take the mean of their samples. Dots are apart from each other, so they
/// carry no background.
pub fn braille(samples: &[Rgb], x: usize, y: usize) -> Cell {
	// A sample is lit when its gray over 255 is more than the middle of its
	// threshold's step, which is the threshold and a half over 64. Both
	// sides are times 255 and 128 here.
	let lit = |(i, c): &(usize, &Rgb)| {
		let step = BAYER[(y + i / 2) % 8][(x + i % 2) % 8];
		u16::from(luma(**c)) * 128 > 255 * (2 * step + 1)
	};
	let dots = || samples.iter().enumerate().filter(lit);
	let bits = dots().fold(0, |bits, (i, _)| bits | (1 << DOTS[i / 2][i % 2]));
	Cell {
		glyph: char::from_u32(0x2800 + bits).unwrap_or(' '),
		fg: mean(dots().map(|(_, c)| *c)),
		bg: None,
	}
}

/// A cell of one sample as an ASCII glyph in the sample's color. The ramp
/// runs from the most ink to the least, which suits dark text on a light
/// page, so the gray is turned over to read right on a dark terminal: a
/// bright sample gets a heavy glyph.
pub fn ascii(sample: Rgb) -> Cell {
	let gray = 255 - usize::from(luma(sample));
	Cell {
		glyph: char::from(RAMP[gray * RAMP.len() / 256]),
		fg: Some(sample),
		bg: None,
	}
}
