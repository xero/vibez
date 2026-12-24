//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{cell::Cell, sync::Arc};

use crossterm::event::KeyEvent;
use ratatui::{buffer::Buffer, layout::Rect, style::Color, text::Line, widgets::Widget};

use crate::{
	app::{Action, Cover, Shared},
	art::{self, Depth, Pixels, Rgb, Style},
	config::Settings,
};

/// One pane's style on this screen, and the cover as it last drew it.
#[derive(Default)]
pub struct State {
	/// The style a key picked for this pane. A pane no key has restyled
	/// draws in `[art] style`.
	style: Option<Style>,
	/// The last cover this pane drew. `draw` gets the state by shared
	/// reference and has to keep it, so it is a cell.
	drawn: Cell<Option<Drawn>>,
}

// What a pane's cells were made from: the picture, the pane's columns and
// rows, the style, and the two `[art]` keys that change a cell.
type Source = (Arc<Pixels>, (u16, u16), Style, f64, Depth);

// A cover as cells, with the colors in the depth `[art] colors` asks for.
// Turning a picture into cells costs far more than drawing them, so a pane
// keeps its cells until their source changes.
struct Drawn {
	source: Source,
	cols: u16,
	rows: u16,
	cells: Vec<(char, Option<Color>, Option<Color>)>,
}

impl Drawn {
	// The picture keeps its shape under `[art] cell_aspect` and is as large
	// as the pane has room for.
	fn new(source: Source) -> Self {
		let (cover, (width, height), style, aspect, depth) = &source;
		let (width, height) = (usize::from(*width), usize::from(*height));
		let (cols, rows) = art::fit(cover.width(), cover.height(), width, height, *aspect);
		let color = |[r, g, b]: Rgb| match depth {
			Depth::Truecolor => Color::Rgb(r, g, b),
			Depth::Indexed => Color::Indexed(art::xterm([r, g, b])),
		};
		let cells = art::render(cover, *style, cols, rows).cells;
		let cells = cells
			.iter()
			.map(|cell| (cell.glyph, cell.fg.map(color), cell.bg.map(color)));
		Self {
			cells: cells.collect(),
			// A side is never longer than the pane's, which is a `u16`.
			cols: cols as u16,
			rows: rows as u16,
			source,
		}
	}
}

pub fn key(_state: &mut State, _shared: &Shared, _key: KeyEvent) -> Vec<Action> {
	Vec::new()
}

/// Steps the pane to the next style, or to the one before, and returns the
/// style it lands on.
pub fn restyle(state: &mut State, cfg: &Settings, forward: bool) -> Style {
	let style = state.style.unwrap_or(cfg.art.style).step(forward);
	state.style = Some(style);
	style
}

/// The current track's cover as text art, in the middle of the pane. With
/// no track there is only a line that names the screen. A track with no
/// cover says so, and a track whose cover the worker hasn't answered for
/// draws nothing, so the cover of the track before never shows under it.
pub fn draw(state: &State, shared: &Shared, cfg: &Settings, area: Rect, buf: &mut Buffer) {
	let cover = match (&shared.track, &shared.cover) {
		(None, _) => return Line::from("album art").render(area, buf),
		(_, Cover::Waiting) => return,
		(_, Cover::Missing) => return Line::from("no album art").render(area, buf),
		(_, Cover::Found(cover)) => cover,
	};
	// A cover is never smaller than one cell, and a pane can have none.
	if area.is_empty() {
		return;
	}
	let source: Source = (
		cover.clone(),
		(area.width, area.height),
		state.style.unwrap_or(cfg.art.style),
		cfg.art.cell_aspect,
		cfg.art.colors,
	);
	let kept = state.drawn.take().filter(|drawn| drawn.source == source);
	let drawn = kept.unwrap_or_else(|| Drawn::new(source));
	let x = area.x + (area.width - drawn.cols) / 2;
	let y = area.y + (area.height - drawn.rows) / 2;
	let places = (0..drawn.rows).flat_map(|row| (0..drawn.cols).map(move |col| (x + col, y + row)));
	for (place, (glyph, fg, bg)) in places.zip(&drawn.cells) {
		let Some(cell) = buf.cell_mut(place) else {
			continue;
		};
		cell.set_char(*glyph);
		// A cell with no color of its own keeps the terminal's.
		if let Some(fg) = fg {
			cell.set_fg(*fg);
		}
		if let Some(bg) = bg {
			cell.set_bg(*bg);
		}
	}
	state.drawn.set(Some(drawn));
}
