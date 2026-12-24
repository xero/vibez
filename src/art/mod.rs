//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

mod decode;
mod encode;

use serde::Deserialize;

pub use decode::decode;
pub use encode::{octant, quadrant, sextant};

/// One color: red, green, and blue.
pub type Rgb = [u8; 3];

/// A picture as rows of colors, top row first. It always holds at least one
/// pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
	width: usize,
	height: usize,
	data: Vec<Rgb>,
}

impl Pixels {
	/// `None` when `data` isn't `width` times `height` pixels, or holds none.
	pub fn new(width: usize, height: usize, data: Vec<Rgb>) -> Option<Self> {
		let fits = width.checked_mul(height) == Some(data.len()) && !data.is_empty();
		fits.then_some(Self {
			width,
			height,
			data,
		})
	}

	pub fn width(&self) -> usize {
		self.width
	}

	pub fn height(&self) -> usize {
		self.height
	}

	/// The picture as `across` by `down` samples, row by row. Each sample is
	/// the mean of the pixels its box covers, and the means are taken on the
	/// sRGB values as they are. A box filter keeps a shrunk cover free of
	/// the sparkle that reading one pixel per sample gives. Enlarging reads
	/// one pixel per sample.
	pub fn resample(&self, across: usize, down: usize) -> Vec<Rgb> {
		let mut samples = Vec::with_capacity(across * down);
		// The edges of box `at` of `of` along a side `side` pixels long. A
		// box is never empty.
		let edges = |at: usize, side: usize, of: usize| {
			let from = at * side / of;
			from..((at + 1) * side / of).max(from + 1)
		};
		for y in 0..down {
			let ys = edges(y, self.height, down);
			for x in 0..across {
				let xs = edges(x, self.width, across);
				let rows = ys.clone().map(|y| &self.data[y * self.width..][xs.clone()]);
				samples.push(mean(rows.flatten().copied()).unwrap_or_default());
			}
		}
		samples
	}

	/// The picture with its longer side cut to `max` pixels, in its own
	/// shape. One that already fits comes back as it is.
	pub fn shrink(self, max: usize) -> Self {
		let long = self.width.max(self.height);
		if long <= max {
			return self;
		}
		let side = |side: usize| ((side * max + long / 2) / long).max(1);
		let (width, height) = (side(self.width), side(self.height));
		Self {
			width,
			height,
			data: self.resample(width, height),
		}
	}
}

// The mean of some colors, each channel rounded half up. `None` for no
// colors.
fn mean(colors: impl Iterator<Item = Rgb>) -> Option<Rgb> {
	let (mut sum, mut count) = ([0u32; 3], 0u32);
	for color in colors {
		for (sum, channel) in sum.iter_mut().zip(color) {
			*sum += u32::from(channel);
		}
		count += 1;
	}
	(count > 0).then(|| sum.map(|sum| ((sum + count / 2) / count) as u8))
}

// The squared distance between two colors. It is the cheapest distance
// there is, and it is enough to tell a cell's two colors apart and to match
// a color to the 256-color cube.
fn distance(a: Rgb, b: Rgb) -> u32 {
	let square = |(a, b): (u8, u8)| u32::from(a.abs_diff(b)).pow(2);
	a.into_iter().zip(b).map(square).sum()
}

/// A way to draw a picture as text. The names are the ones `[art] style`
/// takes and the alert shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
	#[default]
	Half,
	Quadrant,
	Sextant,
	Octant,
	Braille,
	Ascii,
}

impl Style {
	/// The order the styles cycle in.
	pub const ALL: [Style; 6] = [
		Style::Half,
		Style::Quadrant,
		Style::Sextant,
		Style::Octant,
		Style::Braille,
		Style::Ascii,
	];

	pub fn name(self) -> &'static str {
		match self {
			Style::Half => "half",
			Style::Quadrant => "quadrant",
			Style::Sextant => "sextant",
			Style::Octant => "octant",
			Style::Braille => "braille",
			Style::Ascii => "ascii",
		}
	}

	/// The next style, or the previous one, wrapping at both ends.
	pub fn step(self, forward: bool) -> Self {
		let n = Self::ALL.len();
		let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
		Self::ALL[(at + if forward { 1 } else { n - 1 }) % n]
	}

	// How many samples one cell holds, across and down.
	fn samples(self) -> (usize, usize) {
		match self {
			Style::Ascii => (1, 1),
			Style::Half => (1, 2),
			Style::Quadrant => (2, 2),
			Style::Sextant => (2, 3),
			Style::Octant | Style::Braille => (2, 4),
		}
	}
}

/// How many colors the terminal is given. The names are the ones
/// `[art] colors` takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Depth {
	#[default]
	#[serde(rename = "truecolor")]
	Truecolor,
	/// The 256 colors of xterm's palette.
	#[serde(rename = "256")]
	Indexed,
}

/// One character cell. A color that is `None` is the terminal's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
	pub glyph: char,
	pub fg: Option<Rgb>,
	pub bg: Option<Rgb>,
}

/// A picture as text: `rows` rows of `cols` cells, row by row. The colors
/// are always RGB, and whoever writes the cells out applies the color depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
	pub cols: usize,
	pub rows: usize,
	pub cells: Vec<Cell>,
}

/// The largest grid of at most `cols` by `rows` cells that keeps the shape
/// of a `width` by `height` picture, on cells whose width over their height
/// is `aspect`. It is never smaller than one cell.
pub fn fit(width: usize, height: usize, cols: usize, rows: usize, aspect: f64) -> (usize, usize) {
	let (width, height) = (width as f64, height as f64 * aspect);
	let scale = (cols as f64 / width).min(rows as f64 / height);
	// A float rounds half away from zero, which is half up for a side.
	let side = |side: f64, most: usize| (side * scale).round().clamp(1.0, most.max(1) as f64);
	(side(width, cols) as usize, side(height, rows) as usize)
}

/// Draws `src` as exactly `cols` by `rows` cells in `style`. The picture is
/// stretched over the grid, so `fit` picks a grid of the picture's shape
/// first.
pub fn render(src: &Pixels, style: Style, cols: usize, rows: usize) -> Grid {
	let (sx, sy) = style.samples();
	let (across, samples) = (cols * sx, src.resample(cols * sx, rows * sy));
	let mut cells = Vec::with_capacity(cols * rows);
	for cy in 0..rows {
		for cx in 0..cols {
			// A cell's samples, across and then down. The glyph tables number
			// a cell's parts in that order.
			let mut cell = [Rgb::default(); 8];
			for (i, sample) in cell.iter_mut().enumerate().take(sx * sy) {
				*sample = samples[(cy * sy + i / sx) * across + cx * sx + i % sx];
			}
			let cell = &cell[..sx * sy];
			cells.push(match style {
				Style::Half => encode::half(cell[0], cell[1]),
				Style::Quadrant => encode::split(cell, encode::quadrant),
				Style::Sextant => encode::split(cell, encode::sextant),
				Style::Octant => encode::split(cell, encode::octant),
				Style::Braille => encode::braille(cell, cx * sx, cy * sy),
				Style::Ascii => encode::ascii(cell[0]),
			});
		}
	}
	Grid { cols, rows, cells }
}

// xterm's 256colres.pl. Entries 16 to 231 are a cube of six levels to a
// channel, and entries 232 to 255 are a ramp of grays.
fn entry(n: u8) -> Rgb {
	let level = |i: u8| if i == 0 { 0 } else { 55 + 40 * i };
	match n.checked_sub(232) {
		Some(gray) => [8 + 10 * gray; 3],
		None => [(n - 16) / 36, (n - 16) / 6 % 6, (n - 16) % 6].map(level),
	}
}

/// The entry of xterm's 256 colors nearest to `color`. Entries 0 to 15 are
/// never picked, because each terminal sets their colors itself. The lowest
/// entry wins a tie.
pub fn xterm(color: Rgb) -> u8 {
	let nearest = (16..=255).min_by_key(|n| distance(color, entry(*n)));
	nearest.unwrap_or(16)
}
