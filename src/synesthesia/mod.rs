//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

mod analyzer;
mod canvas;
pub mod cava;
mod levels;
mod modes;

use serde::Deserialize;

use crate::art::{Depth, Rgb, Style};

pub use analyzer::{Analyzer, Sound};
pub use canvas::{Cell, Color, Grid};

/// A picture Synesthesia makes of the sound. The names are the ones
/// `[synesthesia] mode` takes and the alert shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
	#[default]
	Bars,
	Mirror,
	Scope,
	Radial,
	Led,
	Goniometer,
	Lorenz,
}

impl Mode {
	/// The order the modes cycle in.
	pub const ALL: [Mode; 7] = [
		Mode::Bars,
		Mode::Mirror,
		Mode::Scope,
		Mode::Radial,
		Mode::Led,
		Mode::Goniometer,
		Mode::Lorenz,
	];

	pub fn name(self) -> &'static str {
		match self {
			Mode::Bars => "bars",
			Mode::Mirror => "mirror",
			Mode::Scope => "scope",
			Mode::Radial => "radial",
			Mode::Led => "led",
			Mode::Goniometer => "goniometer",
			Mode::Lorenz => "lorenz",
		}
	}

	/// The next mode, or the previous one, wrapping at both ends.
	pub fn step(self, forward: bool) -> Self {
		let n = Self::ALL.len();
		let at = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
		Self::ALL[(at + if forward { 1 } else { n - 1 }) % n]
	}
}

/// Which way the goniometer stands. Upright, a mono sound is a vertical
/// line, and flat, it is a horizontal one. The names are the ones
/// `[synesthesia] goniometer` takes and the alert shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
	#[default]
	Vertical,
	Horizontal,
}

impl Orientation {
	pub fn name(self) -> &'static str {
		match self {
			Orientation::Vertical => "vertical",
			Orientation::Horizontal => "horizontal",
		}
	}

	/// The other orientation.
	pub fn flip(self) -> Self {
		match self {
			Orientation::Vertical => Orientation::Horizontal,
			Orientation::Horizontal => Orientation::Vertical,
		}
	}
}

/// How a pane wants its frame drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look<'a> {
	pub mode: Mode,
	pub style: Style,
	/// Only the goniometer reads it.
	pub orientation: Orientation,
	/// The colors of every mode, from quiet to loud. One stop is a flat
	/// color, and with none nothing is drawn.
	pub gradient: &'a [Rgb],
	pub depth: Depth,
	/// A cell's width over its height.
	pub aspect: f64,
}

/// Draws one frame of `sound` as exactly `cols` by `rows` cells. A cell the
/// mode leaves empty is blank and carries no color, so the terminal's own
/// background shows. An area of one cell or less draws nothing.
pub fn draw(sound: &Sound, look: &Look, cols: usize, rows: usize) -> Grid {
	let mut canvas = canvas::Canvas::new(cols, rows, look.style, look.aspect);
	if cols * rows > 1 {
		modes::draw(sound, look, &mut canvas);
	}
	canvas.encode(look.style, look.depth)
}
