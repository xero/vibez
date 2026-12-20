//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{borrow::Cow, cell::Cell};

use crossterm::event::KeyEvent;
use ratatui::{
	buffer::Buffer,
	layout::Rect,
	style::Style,
	text::{Line, Span},
	widgets::Widget,
};

use super::playlists::{cut, file_name, width, window};
use crate::{
	app::{Action, Shared, Tag},
	config::Settings,
	model::tags::{Field, Tags},
};

/// What follows the file's name on line 1 when the file can't be edited.
const LOCKED: &str = "  read-only";

/// One pane's place on the tag screen.
#[derive(Default)]
pub struct State {
	/// A place in the rows under line 1.
	cursor: usize,
	/// The first row the last frame showed. `draw` gets the state by shared
	/// reference and has to keep it, so it is a cell.
	offset: Cell<usize>,
}

// The rows under line 1, each a label and a value: the ten fields in the
// order of `Field::ALL`, the other frames, the format, and the length.
fn rows(tags: &Tags) -> Vec<(&str, Cow<'_, str>)> {
	let fields = Field::ALL.map(|field| (field.label(), tags.field(field).text.as_str()));
	let others = tags.rows.iter().map(|row| (&*row.name, &*row.text));
	let seconds = tags.length.as_secs();
	let length = format!("{}:{:02}", seconds / 60, seconds % 60);
	let rows = fields
		.into_iter()
		.chain(others)
		.chain([("format", &*tags.format)]);
	let rows = rows.map(|(label, value)| (label, value.into()));
	rows.chain([("length", length.into())]).collect()
}

/// Acts on a tag screen key. The cursor is this pane's own, and a key that
/// is refused comes back as the alert that says why.
pub fn tag(state: &mut State, shared: &Shared, key: Tag) -> Vec<Action> {
	let Some(tags) = &shared.sheet else {
		return Vec::new();
	};
	let last = rows(tags).len() - 1;
	let at = state.cursor.min(last);
	// The reason follows the file's name or the field's label, so the alert
	// says what was refused when it cuts the text.
	let alert = |about: &str, why: &str| vec![Action::Alert(format!("{about}: {why}"))];
	match (key, &tags.locked) {
		(Tag::Up, _) => state.cursor = at.saturating_sub(1),
		(Tag::Down, _) => state.cursor = (at + 1).min(last),
		(Tag::Open | Tag::Save, Some(why)) => return alert(&file_name(&tags.path), why),
		// Only the first ten rows are fields. Enter does nothing on a row
		// after them.
		(Tag::Open, None) => {
			if let Some(field) = Field::ALL.get(at)
				&& let Some(why) = tags.field(*field).locked
			{
				return alert(field.label(), why);
			}
		}
		(Tag::Save, None) => {}
	}
	Vec::new()
}

pub fn key(_state: &mut State, _shared: &Shared, _key: KeyEvent) -> Vec<Action> {
	Vec::new()
}

/// Draws the current track's tags: the file's name on line 1, and under it
/// the rows, which scroll when the pane is too short for them. With no
/// track there is only the first line, which names the screen.
pub fn draw(state: &State, shared: &Shared, cfg: &Settings, area: Rect, buf: &mut Buffer) {
	let (sym, colors) = (&cfg.symbols, &cfg.colors);
	let tags = shared.sheet.as_ref();
	// The current track's name shows before the worker has read its tags.
	let current = shared.track.as_ref().map(|track| &track.path);
	let Some(path) = tags.map(|tags| &tags.path).or(current) else {
		return Line::from("track metadata").render(area, buf);
	};
	let muted = Style::new().fg(colors.list_muted);
	let locked = tags.is_some_and(|tags| tags.locked.is_some());
	let room = usize::from(area.width);
	let room = room.saturating_sub(if locked { width(LOCKED) } else { 0 });
	let title = Style::new().fg(colors.list_bar_selected).bold();
	let mut header = vec![Span::styled(cut(&file_name(path), room, cfg), title)];
	header.extend(locked.then(|| Span::styled(LOCKED, muted)));
	Line::from(header).render(area, buf);

	let Some(tags) = tags else { return };
	let list = Rect {
		y: area.y.saturating_add(1),
		height: area.height.saturating_sub(1),
		..area
	};
	let rows = rows(tags);
	let at = state.cursor.min(rows.len() - 1);
	let room = usize::from(list.height);
	let offset = window(
		state.offset.get(),
		at,
		room,
		rows.len(),
		cfg.list.scrolloff.into(),
	);
	state.offset.set(offset);
	// The values start in one column, two cells after the widest label.
	let labels = rows
		.iter()
		.map(|(label, _)| width(label))
		.max()
		.unwrap_or(0);
	let max = usize::from(list.width).saturating_sub(width(&sym.bar) + 1);
	for ((n, (label, value)), row) in rows.iter().enumerate().skip(offset).zip(list.rows()) {
		// The selected row is drawn as the browser draws its own: its bar and
		// its background have their own colors, and its value is bold in the
		// terminal's own color.
		let (bar, text) = match n == at {
			true => (colors.list_bar_selected, Style::new().bold()),
			false => (colors.list_bar, muted),
		};
		if n == at {
			buf.set_style(row, Style::new().bg(colors.list_selected_bg));
		}
		let label = format!(" {:labels$}", cut(label, max, cfg));
		let left = max.saturating_sub(labels + 2);
		Line::from(vec![
			Span::styled(sym.bar.as_str(), Style::new().fg(bar)),
			Span::styled(label, muted.dim()),
			Span::styled(format!("  {}", cut(value, left, cfg)), text),
		])
		.render(row, buf);
	}
}
