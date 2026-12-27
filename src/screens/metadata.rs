//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{borrow::Cow, cell::Cell};

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
	buffer::Buffer,
	layout::Rect,
	style::Style,
	text::{Line, Span},
	widgets::Widget,
};

use super::{
	input::Input,
	list::{cut, file_name, width, window},
};
use crate::{
	app::{Action, Shared, Tag},
	config::Settings,
	model::tags::{Field, Tags},
};

/// What follows the file's name on line 1 when the file can't be edited.
const LOCKED: &str = "  read-only";

/// One pane's place on the tag screen, and the edits it has not saved.
#[derive(Default)]
pub struct State {
	/// A place in the rows under line 1.
	cursor: usize,
	/// The first row the last frame showed. `draw` gets the state by shared
	/// reference and has to keep it, so it is a cell.
	offset: Cell<usize>,
	/// The field that is open, and its value as it is typed.
	open: Option<(Field, Input)>,
	/// The values that were typed and accepted and are not saved yet, in the
	/// order they were accepted.
	edits: Vec<(Field, String)>,
	/// The tags this pane stays on while it has an unsaved edit or an open
	/// field. The current track can change under them, so the pane keeps a
	/// copy of its own.
	held: Option<Tags>,
}

impl State {
	/// Whether a field is open and taking the keys as text.
	pub fn typing(&self) -> bool {
		self.open.is_some()
	}

	// With no open field and no unsaved edit, the pane lets go of its track
	// and follows the current one again.
	fn settle(&mut self) {
		if self.open.is_none() && self.edits.is_empty() {
			self.held = None;
		}
	}
}

// The unsaved value of one field, when it has one.
fn edited(edits: &[(Field, String)], field: Field) -> Option<&str> {
	let mut edits = edits.iter();
	let edit = edits.find(|(edited, _)| *edited == field);
	edit.map(|(_, text)| text.as_str())
}

// The cells an open field needs for its cursor and the character before it.
// With the cursor at the start, the next typed character gets one cell. A
// line of no cells holds only the text after the cursor, so what it lacks is
// the text before.
fn needs(input: &Input, cursor: &str) -> usize {
	let after = input.line(0, "");
	let before = input.text().strip_suffix(after.as_str());
	let last = before.and_then(|text| text.chars().next_back());
	width(cursor) + last.map_or(1, |c| width(c.encode_utf8(&mut [0; 4])))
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

/// Acts on a tag screen key. The cursor and the unsaved edits are this
/// pane's own. A save comes back as an action for `app`, and a key that is
/// refused comes back as the alert that says why.
pub fn tag(state: &mut State, shared: &Shared, key: Tag) -> Vec<Action> {
	let Some(tags) = state.held.as_ref().or(shared.sheet.as_ref()) else {
		return Vec::new();
	};
	let last = rows(tags).len() - 1;
	let at = state.cursor.min(last);
	// The alert cuts a long text at the right. A field's label is short, so
	// it leads its reason. A file's name can fill the alert alone, so it
	// follows the reason, and line 1 names the file as well.
	let alert = |lead: &str, rest: &str| vec![Action::Alert(format!("{lead}: {rest}"))];
	match (key, &tags.locked) {
		// A step past either end wraps to the other.
		(Tag::Up, _) => state.cursor = (at + last) % (last + 1),
		(Tag::Down, _) => state.cursor = (at + 1) % (last + 1),
		(Tag::Open | Tag::Save, Some(why)) => return alert(why, &file_name(&tags.path)),
		// Only the first ten rows are fields. Enter does nothing on a row
		// after them.
		(Tag::Open, None) => {
			if let Some(&field) = Field::ALL.get(at) {
				let value = tags.field(field);
				if let Some(why) = value.locked {
					return alert(field.label(), why);
				}
				// The field opens with the value its row shows, and from here
				// the pane stays on this track.
				let text = edited(&state.edits, field).unwrap_or(&value.text);
				state.open = Some((field, Input::new(text.into())));
				let copy = state.held.is_none().then(|| tags.clone());
				state.held = copy.or(state.held.take());
			}
		}
		(Tag::Save, None) if !state.edits.is_empty() => {
			return vec![Action::Save(tags.path.clone(), state.edits.clone())];
		}
		(Tag::Save, None) => {}
		(Tag::Drop, _) => {
			state.edits.clear();
			state.settle();
		}
	}
	Vec::new()
}

/// Takes a key for the open field. Only a pane with a field open gets a key
/// here, because every other tag screen key has a row in the keymap.
pub fn key(state: &mut State, _shared: &Shared, key: KeyEvent) -> Vec<Action> {
	let Some((field, input)) = &mut state.open else {
		return Vec::new();
	};
	match key.code {
		// Esc drops what was typed, and an edit accepted before it stays.
		KeyCode::Esc => {}
		KeyCode::Enter => {
			let (field, text) = (*field, input.text().to_owned());
			// A value typed back to what the file holds is no edit. It is
			// never checked, so a file's own value closes its field even
			// when the field would refuse it as a new one.
			let held = state.held.as_ref().map(|tags| &tags.field(field).text);
			let edit = held != Some(&text);
			// A value the field can't hold stays open, so it can be fixed
			// and tried again.
			if edit && let Err(why) = field.check(&text) {
				return vec![Action::Alert(format!("{why:#}"))];
			}
			state.edits.retain(|(edited, _)| *edited != field);
			if edit {
				state.edits.push((field, text));
			}
		}
		_ => {
			input.key(key);
			return Vec::new();
		}
	}
	state.open = None;
	state.settle();
	Vec::new()
}

/// Puts a paste in the open field. With no field open it goes nowhere.
pub fn paste(state: &mut State, text: &str) {
	if let Some((_, input)) = &mut state.open {
		input.insert(text);
	}
}

/// Follows a save that landed. The edits are in the file now, so the pane
/// has nothing unsaved and goes back to the current track.
pub fn saved(state: &mut State) {
	state.edits.clear();
	state.settle();
}

/// Draws the tags of the current track, or of the track this pane stays
/// on: the file's name on line 1, and under it the rows, which scroll when
/// the pane is too short for them. With no track there is only the first
/// line, which names the screen.
pub fn draw(state: &State, shared: &Shared, cfg: &Settings, area: Rect, buf: &mut Buffer) {
	let (sym, colors) = (&cfg.symbols, &cfg.colors);
	let tags = state.held.as_ref().or(shared.sheet.as_ref());
	// The current track's name shows before the worker has read its tags.
	let current = shared.track.as_ref().map(|track| &track.path);
	let Some(path) = tags.map(|tags| &tags.path).or(current) else {
		return Line::from("track metadata").render(area, buf);
	};
	let muted = Style::new().fg(colors.list_muted);
	let name = file_name(path);
	let named = |room: usize| cut(&name, room, cfg);
	let room = usize::from(area.width);
	// `read-only` follows the name only where a character of the name shows
	// beside it. A narrower line 1 holds the name alone.
	let beside = named(room.saturating_sub(width(LOCKED)));
	let gone = beside != name && (beside.is_empty() || beside == sym.ellipsis);
	let locked = tags.is_some_and(|tags| tags.locked.is_some()) && !gone;
	let name = if locked { beside } else { named(room) };
	let title = Style::new().fg(colors.list_bar_selected).bold();
	let mut header = vec![Span::styled(name, title)];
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
	// The values start in one column, two cells after the widest label. The
	// labels take at most half of the cells a row has after its bar, so a
	// narrow pane cuts the long ones. A value gets what is left, which can be none.
	let max = usize::from(list.width).saturating_sub(width(&sym.bar) + 1);
	let labels = rows
		.iter()
		.map(|(label, _)| width(label))
		.max()
		.unwrap_or(0)
		.min(max / 2);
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
		let label = format!(" {:labels$}", cut(label, labels, cfg));
		// A field shows its unsaved value with the marker after it, and an
		// open field shows what is typed, with the cursor in it.
		let field = Field::ALL.get(n);
		let edit = field.and_then(|field| edited(&state.edits, *field));
		let open = state.open.as_ref().filter(|open| Some(&open.0) == field);
		let mut marker = match edit {
			Some(_) if !sym.unsaved.is_empty() => format!(" {}", sym.unsaved),
			_ => String::new(),
		};
		let mut left = max.saturating_sub(labels + 2 + width(&marker));
		// An open field that the marker leaves too few cells to show what is
		// typed takes the marker's cells.
		if open.is_some_and(|(_, input)| left < needs(input, &sym.cursor)) {
			marker.clear();
			left = max.saturating_sub(labels + 2);
		}
		let value = match open {
			Some((_, input)) => input.line(left, &sym.cursor),
			None => cut(edit.unwrap_or(value), left, cfg),
		};
		Line::from(vec![
			Span::styled(sym.bar.as_str(), Style::new().fg(bar)),
			Span::styled(label, muted.dim()),
			Span::styled(format!("  {value}"), text),
			Span::styled(marker, Style::new().fg(colors.list_accent)),
		])
		.render(row, buf);
	}
}
