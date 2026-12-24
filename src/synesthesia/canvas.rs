//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::collections::HashMap;

use crate::art::{self, Depth, Rgb, Style};

// The Unicode Standard, Braille Patterns. The bit of each dot, by the dot's
// row and then its column. `art` keeps its own copy of this table private.
const DOTS: [[u8; 2]; 4] = [[0, 3], [1, 4], [2, 5], [6, 7]];

// The glyphs of the ASCII style. The index is a mask of the cell's thirds:
// 1 is the top, 2 the middle, and 4 the bottom.
const RAMP: [char; 8] = [' ', '\'', '-', '"', '_', ':', '=', '#'];

/// A cell's color, in the depth the caller asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
	Rgb(Rgb),
	/// An entry of xterm's 256 colors.
	Indexed(u8),
}

/// One character cell. A color that is `None` is the terminal's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
	pub glyph: char,
	pub fg: Option<Color>,
	pub bg: Option<Color>,
	pub bold: bool,
	/// The cell is drawn in reverse video.
	pub reversed: bool,
}

impl Cell {
	/// A cell with nothing drawn in it.
	pub const BLANK: Cell = Cell {
		glyph: ' ',
		fg: None,
		bg: None,
		bold: false,
		reversed: false,
	};
}

/// A frame as text: `rows` rows of `cols` cells, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
	pub cols: usize,
	pub rows: usize,
	pub cells: Vec<Cell>,
}

/// A sheet of dots, a few to each cell. A mode plots dots and knows nothing
/// of glyphs. `encode` turns each cell's dots straight into one glyph, and a
/// cell with no dot stays the terminal's own.
pub(super) struct Canvas {
	/// The sheet's width and height, in dots.
	pub w: i64,
	pub h: i64,
	/// How many dots one cell holds, across and down.
	pub sx: usize,
	pub sy: usize,
	cols: usize,
	rows: usize,
	aspect: f64,
	// Each dot's color and its priority.
	dots: Vec<Option<(Rgb, f32)>>,
	bold: Vec<bool>,
}

impl Canvas {
	pub fn new(cols: usize, rows: usize, style: Style, aspect: f64) -> Self {
		// The ASCII style takes three dots down, so a bar can stop a third
		// of the way up a cell.
		let (sx, sy) = match style {
			Style::Ascii => (1, 3),
			Style::Half => (1, 2),
			Style::Quadrant => (2, 2),
			Style::Sextant => (2, 3),
			Style::Octant | Style::Braille => (2, 4),
		};
		Self {
			w: (cols * sx) as i64,
			h: (rows * sy) as i64,
			sx,
			sy,
			cols,
			rows,
			aspect,
			dots: vec![None; cols * sx * rows * sy],
			bold: vec![false; cols * rows],
		}
	}

	/// A dot's width and its height, in cell heights. A shape drawn in
	/// these units keeps its proportions on any cell.
	pub fn dot(&self) -> (f64, f64) {
		(self.aspect / self.sx as f64, 1.0 / self.sy as f64)
	}

	// Where a dot sits in `dots`, when it is on the sheet.
	fn at(&self, x: i64, y: i64) -> Option<usize> {
		let on = (0..self.w).contains(&x) && (0..self.h).contains(&y);
		on.then(|| (y * self.w + x) as usize)
	}

	/// Lights a dot. Where two land on one dot the higher priority wins,
	/// and a cell takes the color of its highest dot by priority.
	pub fn plot(&mut self, x: i64, y: i64, color: Rgb, priority: f32) {
		let Some(at) = self.at(x, y) else {
			return;
		};
		if self.dots[at].is_none_or(|(_, held)| held < priority) {
			self.dots[at] = Some((color, priority));
		}
	}

	/// Lights a column of dots from `y0` to `y1`, both included.
	pub fn column(&mut self, x: i64, y0: i64, y1: i64, color: Rgb, priority: f32) {
		// Dots off the sheet draw nothing, so the run stops at its edges.
		for y in y0.min(y1).max(0)..=y0.max(y1).min(self.h - 1) {
			self.plot(x, y, color, priority);
		}
	}

	/// Makes the cell that holds a dot bold.
	pub fn embolden(&mut self, x: i64, y: i64) {
		if self.at(x, y).is_some() {
			let (cx, cy) = (x as usize / self.sx, y as usize / self.sy);
			self.bold[cy * self.cols + cx] = true;
		}
	}

	/// The sheet as cells in `style`, with every color in `depth`.
	pub fn encode(&self, style: Style, depth: Depth) -> Grid {
		// `art::xterm` searches all of the palette for one color. A frame
		// holds few colors and many cells, so each color is searched once.
		let mut entries = HashMap::new();
		let mut color = |color: Rgb| match depth {
			Depth::Truecolor => Color::Rgb(color),
			Depth::Indexed => {
				Color::Indexed(*entries.entry(color).or_insert_with(|| art::xterm(color)))
			}
		};
		let across = self.cols * self.sx;
		let mut cells = Vec::with_capacity(self.cols * self.rows);
		for cy in 0..self.rows {
			for cx in 0..self.cols {
				// The cell's dots, across and then down, which is the order
				// the glyph tables of `art` number a cell's parts in.
				let mut lit = [None; 8];
				let (mut mask, mut best) = (0u8, None::<(Rgb, f32)>);
				for (i, lit) in lit.iter_mut().enumerate().take(self.sx * self.sy) {
					let dot = (cy * self.sy + i / self.sx) * across + cx * self.sx + i % self.sx;
					let Some((color, priority)) = self.dots[dot] else {
						continue;
					};
					mask |= 1 << i;
					*lit = Some(color);
					if best.is_none_or(|(_, held)| held < priority) {
						best = Some((color, priority));
					}
				}
				let Some((fg, _)) = best else {
					cells.push(Cell::BLANK);
					continue;
				};
				let (glyph, fg, bg, reversed) = match style {
					// As in `art`, the glyph is always the lower half block,
					// because some fonts draw one of the two half blocks a
					// pixel short. An upper half alone has no background to
					// show through, so it is the lower block in reverse
					// video.
					Style::Half => match (lit[0], lit[1]) {
						(Some(upper), Some(lower)) if upper == lower => {
							('\u{2588}', upper, None, false)
						}
						(Some(upper), Some(lower)) => ('\u{2584}', lower, Some(upper), false),
						(Some(upper), None) => ('\u{2584}', upper, None, true),
						(None, _) => ('\u{2584}', fg, None, false),
					},
					Style::Quadrant => (art::quadrant(mask), fg, None, false),
					Style::Sextant => (art::sextant(mask), fg, None, false),
					Style::Octant => (art::octant(mask), fg, None, false),
					Style::Braille => {
						let dots = (0..8).filter(|i| mask >> i & 1 == 1);
						let bits = dots.fold(0, |bits, i| bits | 1 << DOTS[i / 2][i % 2]);
						let glyph = char::from_u32(0x2800 + bits).unwrap_or(' ');
						(glyph, fg, None, false)
					}
					Style::Ascii => (RAMP[usize::from(mask & 7)], fg, None, false),
				};
				cells.push(Cell {
					glyph,
					fg: Some(color(fg)),
					bg: bg.map(&mut color),
					bold: self.bold[cy * self.cols + cx],
					reversed,
				});
			}
		}
		Grid {
			cols: self.cols,
			rows: self.rows,
			cells,
		}
	}
}
