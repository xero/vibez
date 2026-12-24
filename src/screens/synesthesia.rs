//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use crossterm::event::KeyEvent;
use ratatui::{
	buffer::Buffer,
	layout::Rect,
	style::{Color, Modifier},
	text::Line,
	widgets::Widget,
};

use crate::{
	app::{Action, Shared},
	art::Style,
	config::Settings,
	synesthesia::{self, Look, Mode, Orientation},
};

/// What the keys picked for one pane on this screen. A pane no key has
/// changed draws as `[synesthesia]` says.
#[derive(Default)]
pub struct State {
	mode: Option<Mode>,
	style: Option<Style>,
	orientation: Option<Orientation>,
}

pub fn key(_state: &mut State, _shared: &Shared, _key: KeyEvent) -> Vec<Action> {
	Vec::new()
}

/// Steps the pane to the next style, or to the one before, and returns the
/// style it lands on.
pub fn restyle(state: &mut State, cfg: &Settings, forward: bool) -> Style {
	let style = state.style.unwrap_or(cfg.synesthesia.style).step(forward);
	state.style = Some(style);
	style
}

/// Steps the pane to the next mode, or to the one before, and returns the
/// mode it lands on.
pub fn remode(state: &mut State, cfg: &Settings, forward: bool) -> Mode {
	let mode = state.mode.unwrap_or(cfg.synesthesia.mode).step(forward);
	state.mode = Some(mode);
	mode
}

/// Turns the pane's goniometer the other way, and returns the way it lands
/// on. The pane keeps it while it draws another mode.
pub fn flip(state: &mut State, cfg: &Settings) -> Orientation {
	let way = state.orientation.unwrap_or(cfg.synesthesia.goniometer);
	state.orientation = Some(way.flip());
	way.flip()
}

/// The sound as the pane's mode draws it, over the whole pane. While the
/// analyzer is idle there is only a line that names the screen. It is idle
/// until it has heard a sample, and again once the app has started it over,
/// which it does when the player says the sound is over.
/// The gradient comes from `[synesthesia]`, and a cell's shape and the color
/// depth from `[art]`.
pub fn draw(state: &State, shared: &Shared, cfg: &Settings, area: Rect, buf: &mut Buffer) {
	let sound = shared.synesthesia.sound();
	if sound.rate == 0 {
		return Line::from("synesthesia").render(area, buf);
	}
	let set = &cfg.synesthesia;
	let look = Look {
		mode: state.mode.unwrap_or(set.mode),
		style: state.style.unwrap_or(set.style),
		orientation: state.orientation.unwrap_or(set.goniometer),
		gradient: &set.gradient,
		depth: cfg.art.colors,
		aspect: cfg.art.cell_aspect,
	};
	let grid = synesthesia::draw(sound, &look, area.width.into(), area.height.into());
	let color = |color| match color {
		synesthesia::Color::Rgb([r, g, b]) => Color::Rgb(r, g, b),
		synesthesia::Color::Indexed(entry) => Color::Indexed(entry),
	};
	// The grid holds one cell for each place in the pane, row by row.
	for (place, drawn) in area.positions().zip(&grid.cells) {
		let Some(cell) = buf.cell_mut(place) else {
			continue;
		};
		cell.set_char(drawn.glyph);
		// A cell with no color of its own keeps the terminal's.
		if let Some(fg) = drawn.fg {
			cell.set_fg(color(fg));
		}
		if let Some(bg) = drawn.bg {
			cell.set_bg(color(bg));
		}
		if drawn.bold {
			cell.modifier.insert(Modifier::BOLD);
		}
		if drawn.reversed {
			cell.modifier.insert(Modifier::REVERSED);
		}
	}
}
