//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	borrow::Cow,
	cell::Cell,
	iter,
	path::{Path, PathBuf},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
	buffer::Buffer,
	layout::Rect,
	style::Style,
	text::{Line, Span},
	widgets::Widget,
};

use crate::{
	app::{Action, Browse, Change, Edit, Shared},
	config::Settings,
	model::playlist,
	player,
};

/// The name the library's files are listed under.
const LIBRARY: &str = "library";

/// One pane's place in the browser: its pages, each with its own cursor and
/// find, and what the header line is taking from the keyboard.
#[derive(Default)]
pub struct State {
	top: Page,
	/// The pages opened over the top page. The last one shows.
	over: Vec<Page>,
	prompt: Option<Prompt>,
	/// The row the cursor goes to once the move this pane asked for lands.
	moved: Option<usize>,
	/// The first row the last frame showed, and how many rows it had room
	/// for. `draw` gets the state by shared reference and has to keep both,
	/// so they are cells.
	offset: Cell<usize>,
	room: Cell<usize>,
}

#[derive(Default)]
struct Page {
	kind: Kind,
	/// A place in the whole list, whatever the find shows of it.
	cursor: usize,
	/// An empty find hides nothing.
	find: String,
}

#[derive(Default)]
enum Kind {
	#[default]
	Top,
	/// One list's tracks. No name means the library.
	Tracks(Option<String>),
	/// The playlists, to pick the one this track is added to. The name is the
	/// list the track sits in, and no name means the library.
	Pick(PathBuf, Option<String>),
}

enum Prompt {
	/// A playlist's name, and the cursor's place in it, counted in
	/// characters. `from` is the playlist being renamed. A new one has none.
	Name {
		text: String,
		at: usize,
		from: Option<String>,
	},
	/// The question before this playlist is deleted.
	Delete(String),
	/// The showing page's find.
	Find,
}

/// A list's name, and its tracks or the reason they can't be read. No name
/// means the library.
type List<'a> = (Option<&'a str>, Result<&'a [PathBuf], &'a str>);

/// What a page lists. The top page and the pick page list lists.
enum Rows<'a> {
	Lists(Vec<List<'a>>),
	Tracks(&'a [PathBuf]),
}

fn tracks<'a>(shared: &'a Shared, list: Option<&str>) -> Option<&'a [PathBuf]> {
	match list {
		None => shared.library.as_deref(),
		Some(name) => {
			let list = shared.playlists.iter().find(|list| list.name == name)?;
			list.tracks.as_deref().ok()
		}
	}
}

fn rows<'a>(kind: &Kind, shared: &'a Shared) -> Rows<'a> {
	let playlists = shared.playlists.iter().map(|list| {
		let tracks = list.tracks.as_deref().map_err(String::as_str);
		(Some(list.name.as_str()), tracks)
	});
	match kind {
		Kind::Top => {
			let library = shared.library.as_deref().map(|tracks| (None, Ok(tracks)));
			Rows::Lists(library.into_iter().chain(playlists).collect())
		}
		Kind::Pick(..) => Rows::Lists(playlists.collect()),
		Kind::Tracks(list) => Rows::Tracks(tracks(shared, list.as_deref()).unwrap_or_default()),
	}
}

fn file_name(path: &Path) -> Cow<'_, str> {
	path.file_name()
		.unwrap_or(path.as_os_str())
		.to_string_lossy()
}

// A track's title and artist. They are its tags once the worker has read
// them, and its file name alone until then.
fn names<'a>(shared: &'a Shared, path: &'a Path) -> (Cow<'a, str>, Option<&'a str>) {
	match shared.tags.get(path) {
		Some(track) => (track.title.as_str().into(), track.artist.as_deref()),
		None => (file_name(path), None),
	}
}

// The worker says whether the file is there, so a row is grey only once its
// tags arrive.
fn missing(shared: &Shared, path: &Path) -> bool {
	shared.tags.get(path).is_some_and(|track| track.missing)
}

impl Rows<'_> {
	fn len(&self) -> usize {
		match self {
			Rows::Lists(lists) => lists.len(),
			Rows::Tracks(tracks) => tracks.len(),
		}
	}

	// The rows a find leaves on the page, as places in the whole list. A find
	// hides rows and never changes the list. Each of its words has to be in
	// the row's text, in any letter case. That text is a list's name, or a
	// track's title, artist, and file name.
	fn shown(&self, shared: &Shared, find: &str) -> Vec<usize> {
		// A find with no word hides nothing, and every frame asks. So a long
		// list is spared the text of each of its rows.
		if find.trim().is_empty() {
			return (0..self.len()).collect();
		}
		let find = find.to_lowercase();
		let text = |i: usize| match self {
			Rows::Lists(lists) => lists[i].0.unwrap_or(LIBRARY).to_lowercase(),
			Rows::Tracks(tracks) => {
				let (title, artist) = names(shared, &tracks[i]);
				let (artist, file) = (artist.unwrap_or_default(), file_name(&tracks[i]));
				format!("{title} {artist} {file}").to_lowercase()
			}
		};
		let found = |i: &usize| {
			let text = text(*i);
			find.split_whitespace().all(|word| text.contains(word))
		};
		(0..self.len()).filter(found).collect()
	}

	// One row, cut to `max` cells: the bar, a marker on a list or on the
	// current track, the label, and a subtitle when more than three cells
	// are left for it.
	fn line(
		&self,
		i: usize,
		selected: bool,
		max: usize,
		shared: &Shared,
		cfg: &Settings,
	) -> Line<'_> {
		let (sym, colors) = (&cfg.symbols, &cfg.colors);
		let muted = Style::new().fg(colors.list_muted);
		let (marker, label, subtitle, missing) = match self {
			Rows::Lists(lists) => {
				let (name, tracks) = lists[i];
				let marker = Span::styled(sym.list.clone(), Style::new().fg(colors.list_bar));
				let count = tracks.ok().map(|tracks| tracks.len().to_string());
				(Some(marker), name.unwrap_or(LIBRARY).into(), count, false)
			}
			Rows::Tracks(tracks) => {
				let (title, artist) = names(shared, &tracks[i]);
				let current = shared.track.as_ref().is_some_and(|t| t.path == tracks[i]);
				let style = match shared.state {
					player::State::Playing => Style::new().fg(colors.list_accent).bold(),
					_ => Style::new().dim(),
				};
				let marker = current.then(|| Span::styled(sym.playing.clone(), style));
				let missing = missing(shared, &tracks[i]);
				(marker, title, artist.map(String::from), missing)
			}
		};
		// The selected row's text is bold in the terminal's own color. A track
		// whose file is missing has its own color on either row, and no bold.
		let (bar, text) = match selected {
			true => (colors.list_bar_selected, Style::new().bold()),
			false => (colors.list_bar, muted),
		};
		let text = match missing {
			true => Style::new().fg(colors.list_missing),
			false => text,
		};
		let mut max = max.saturating_sub(width(&sym.bar) + 1);
		let mut spans = vec![Span::styled(sym.bar.clone(), Style::new().fg(bar))];
		if let Some(marker) = marker {
			max = max.saturating_sub(marker.width() + 1);
			spans.extend([Span::raw(" "), marker]);
		}
		let label = cut(&label, max, cfg);
		let used = width(&label) + 1;
		spans.push(Span::styled(format!(" {label}"), text));
		let separator = format!(" {} ", sym.separator);
		let left = max.saturating_sub(used + width(&separator));
		if let Some(subtitle) = subtitle.filter(|_| left > 3) {
			spans.push(Span::styled(separator, Style::new().fg(colors.list_bar)));
			spans.push(Span::styled(cut(&subtitle, left, cfg), muted.dim()));
		}
		Line::from(spans)
	}
}

impl Page {
	fn new(kind: Kind) -> Self {
		Self {
			kind,
			..Self::default()
		}
	}

	// A cursor past the end moves to the last row. One on a row the find
	// hides moves to the first row it shows.
	fn settle(&mut self, shared: &Shared) {
		let rows = rows(&self.kind, shared);
		self.cursor = self.cursor.min(rows.len().saturating_sub(1));
		let shown = rows.shown(shared, &self.find);
		if !shown.contains(&self.cursor) {
			self.cursor = shown.first().copied().unwrap_or(0);
		}
	}
}

impl State {
	fn page(&self) -> &Page {
		self.over.last().unwrap_or(&self.top)
	}

	/// Whether the header line is taking the keys as text.
	pub fn typing(&self) -> bool {
		self.prompt.is_some()
	}
}

/// Acts on a browser key. The cursor and the pages are this pane's own, and
/// everything else it asks for comes back as actions.
pub fn browse(state: &mut State, shared: &Shared, key: Browse) -> Vec<Action> {
	// A move that failed gets no answer, so the next key drops the row it
	// left waiting.
	state.moved = None;
	let room = state.room.get().max(1);
	let page = state.over.last_mut().unwrap_or(&mut state.top);
	let rows = rows(&page.kind, shared);
	let shown = rows.shown(shared, &page.find);
	let place = shown.iter().position(|&i| i == page.cursor);
	// The cursor moves over the shown rows and stops at the ends.
	let (at, last) = (place.unwrap_or(0), shown.len().saturating_sub(1));
	let to = match key {
		Browse::Up => Some(at.saturating_sub(1)),
		Browse::Down => Some(at + 1),
		Browse::First => Some(0),
		Browse::Last => Some(last),
		Browse::PageUp => Some(at.saturating_sub(room)),
		Browse::PageDown => Some(at + room),
		_ => None,
	};
	if let Some(to) = to {
		page.cursor = shown.get(to.min(last)).copied().unwrap_or(0);
		return Vec::new();
	}

	// The row under the cursor. An empty page has none.
	let picked = place.map(|_| page.cursor);
	let mut asked = Vec::new();
	match (key, &rows, picked) {
		(Browse::Back, ..) if !page.find.is_empty() => page.find.clear(),
		(Browse::Back, ..) => {
			state.over.pop();
		}
		(Browse::Find, ..) => state.prompt = Some(Prompt::Find),
		(Browse::New, ..) => {
			let (text, from) = (String::new(), None);
			state.prompt = Some(Prompt::Name { text, at: 0, from });
		}
		(Browse::Open, Rows::Tracks(tracks), Some(i)) => {
			asked.push(Action::Play(tracks.to_vec(), i));
		}
		(Browse::Open, Rows::Lists(lists), Some(i)) => match (lists[i], &page.kind) {
			((_, Err(why)), Kind::Pick(..)) => asked.push(Action::Alert(why.into())),
			// The pick page lists only playlists, so the row has a name. The
			// page stays up until `changed` says the track went in.
			((Some(name), Ok(_)), Kind::Pick(track, from)) => {
				let add = Change::Add(track.clone(), from.clone());
				asked.push(Action::List(Edit::Track(name.into(), add)));
			}
			// A playlist's page opens, and `app` reads the playlist's file
			// again, so the page shows the file as it is now. A list that
			// failed to read is tried again the same way, and `changed`
			// closes its page when the read still fails. The library has no
			// file to read.
			((name, _), _) => {
				let kind = Kind::Tracks(name.map(String::from));
				state.over.push(Page::new(kind));
				asked.extend(name.map(|name| Action::Refresh(name.into())));
			}
		},
		// A grey row of a locked list goes into no other list, so `a` on it
		// is refused here, with the reason `model` gives at the pick. The
		// shared data says both, the lock as of the list's last read and the
		// grey as of the worker's last answer. Any other row gets the pick
		// page. The pick keeps the list the track sits in, and `app` has
		// `model` refuse a track that a locked list found no file for.
		(Browse::Add, Rows::Tracks(tracks), Some(i)) => {
			if let Kind::Tracks(list) = &page.kind {
				let locked = |name: &str| {
					let mut lists = shared.playlists.iter();
					lists.any(|list| list.locked && list.name == name)
				};
				let dead = missing(shared, &tracks[i]);
				if let Some(name) = list.as_deref().filter(|name| dead && locked(name)) {
					let why = format!("{name}: {}", playlist::LOCKED);
					asked.push(Action::Alert(why));
				} else {
					let pick = Kind::Pick(tracks[i].clone(), list.clone());
					state.over.push(Page::new(pick));
				}
			}
		}
		// The library is read-only, so only a row with a name is renamed,
		// deleted, or changed.
		(Browse::Rename | Browse::Delete, Rows::Lists(lists), Some(i)) => {
			if let (Kind::Top, Some(name)) = (&page.kind, lists[i].0) {
				let (text, from) = (name.to_owned(), Some(name.to_owned()));
				state.prompt = Some(match key {
					Browse::Rename => Prompt::Name {
						at: text.chars().count(),
						text,
						from,
					},
					_ => Prompt::Delete(text),
				});
			}
		}
		(Browse::Delete | Browse::MoveDown | Browse::MoveUp, Rows::Tracks(tracks), Some(i)) => {
			if let Kind::Tracks(Some(name)) = &page.kind {
				let moved = match key {
					Browse::Delete => Some(i),
					// A find hides rows, so there is no next row to trade
					// places with while one is on.
					_ if !page.find.is_empty() => None,
					Browse::MoveDown => Some(i + 1).filter(|to| *to < tracks.len()),
					_ => i.checked_sub(1),
				};
				if let Some(to) = moved {
					// The change names the track as well as its row, and
					// `app` makes it in the list as the file holds it now.
					let track = tracks[i].clone();
					let change = match key {
						Browse::Delete => Change::Remove(i, track),
						_ => Change::Move(i, to, track),
					};
					asked.push(Action::List(Edit::Track(name.clone(), change)));
					// The cursor follows a moved track, once `changed` says
					// the move landed.
					state.moved = Some(to);
				}
			}
		}
		_ => {}
	}
	asked
}

fn byte(text: &str, at: usize) -> usize {
	text.char_indices().nth(at).map_or(text.len(), |(i, _)| i)
}

/// Takes a key for the header line. Only a pane with the header line open
/// gets a key here, because every other browser key has a row in the keymap.
pub fn key(state: &mut State, shared: &Shared, key: KeyEvent) -> Vec<Action> {
	// A character typed with ctrl or alt held isn't text. With both held it
	// is, because Windows reports AltGr as the two together.
	let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
	let held = key.modifiers - KeyModifiers::SHIFT;
	let typed = match key.code {
		KeyCode::Char(c) if held.is_empty() || held == altgr => Some(c),
		_ => None,
	};
	state.moved = None;
	let page = state.over.last_mut().unwrap_or(&mut state.top);
	match &mut state.prompt {
		None => {}
		// `y` deletes, and any other key takes the question away.
		Some(Prompt::Delete(name)) => {
			let asked = (typed == Some('y')).then(|| Action::List(Edit::Delete(name.clone())));
			state.prompt = None;
			return asked.into_iter().collect();
		}
		Some(Prompt::Find) => {
			match (key.code, typed) {
				(_, Some(c)) => page.find.push(c),
				(KeyCode::Backspace, _) => {
					page.find.pop();
				}
				// Enter keeps the find, and Esc clears it.
				(KeyCode::Enter, _) => state.prompt = None,
				(KeyCode::Esc, _) => {
					page.find.clear();
					state.prompt = None;
				}
				_ => {}
			}
			page.settle(shared);
		}
		Some(Prompt::Name { text, at, from }) => match (key.code, typed) {
			(_, Some(c)) => {
				text.insert(byte(text, *at), c);
				*at += 1;
			}
			(KeyCode::Left, _) => *at = at.saturating_sub(1),
			(KeyCode::Right, _) => *at = (*at + 1).min(text.chars().count()),
			(KeyCode::Backspace, _) if *at > 0 => {
				*at -= 1;
				text.remove(byte(text, *at));
			}
			(KeyCode::Esc, _) => state.prompt = None,
			// The name stays up until `changed` says the change landed, so a
			// refused name can be fixed and tried again.
			(KeyCode::Enter, _) => {
				let edit = match (from, &page.kind) {
					// A list keeps the name it has, so there is nothing to ask.
					(Some(from), _) if from == text => {
						state.prompt = None;
						return Vec::new();
					}
					(Some(from), _) => Edit::Rename(from.clone(), text.clone()),
					// A list named on the pick page starts with the track.
					(None, Kind::Pick(track, from)) => {
						Edit::New(text.clone(), vec![track.clone()], from.clone())
					}
					(None, _) => Edit::New(text.clone(), Vec::new(), None),
				};
				return vec![Action::List(edit)];
			}
			_ => {}
		},
	}
	Vec::new()
}

/// Follows a change to the playlists. `asked` marks the pane that asked for
/// it, and whatever that pane kept waiting for the answer happens now: a
/// typed name is accepted, a pick page closes, and the cursor follows a
/// moved track. A change that failed or was refused never gets here as
/// `asked`, so all three stay as they were. A playlist read again on an open
/// gets here too, with no pane marked, because no pane is waiting on it.
pub fn changed(state: &mut State, shared: &Shared, asked: bool) {
	let named = |prompt: &mut Prompt| asked && matches!(prompt, Prompt::Name { .. });
	let name = state.prompt.take_if(named);
	let moved = state.moved.take().filter(|_| asked);
	match state.page().kind {
		// The track went into the list, picked or new, so the pick is over.
		Kind::Pick(..) if asked => {
			state.over.pop();
		}
		// The cursor goes to the list under its new name.
		Kind::Top => {
			if let (Some(Prompt::Name { text, .. }), Rows::Lists(lists)) =
				(name, rows(&Kind::Top, shared))
			{
				let at = lists.iter().position(|list| list.0 == Some(&text));
				state.top.cursor = at.unwrap_or(state.top.cursor);
			}
		}
		Kind::Tracks(_) => {
			if let (Some(to), Some(page)) = (moved, state.over.last_mut()) {
				page.cursor = to;
			}
		}
		Kind::Pick(..) => {}
	}
	// A page whose playlist is gone, or can no longer be read, closes, with
	// every page over it.
	let gone = |page: &Page| match &page.kind {
		Kind::Tracks(Some(name)) => tracks(shared, Some(name)).is_none(),
		_ => false,
	};
	if let Some(at) = state.over.iter().position(gone) {
		state.over.truncate(at);
		state.prompt = None;
	}
	for page in iter::once(&mut state.top).chain(&mut state.over) {
		page.settle(shared);
	}
}

// Text is measured and cut in terminal cells, so a wide character counts as
// the two cells it takes.
fn width(text: &str) -> usize {
	Span::raw(text).width()
}

// A text too wide for `max` cells is cut, and ends in the ellipsis.
fn cut(text: &str, max: usize, cfg: &Settings) -> String {
	if width(text) <= max {
		return text.into();
	}
	let ellipsis = &cfg.symbols.ellipsis;
	let mut room = max.saturating_sub(width(ellipsis));
	let mut kept = String::new();
	for c in text.chars() {
		let cells = width(c.encode_utf8(&mut [0; 4]));
		if cells > room {
			break;
		}
		room -= cells;
		kept.push(c);
	}
	kept + ellipsis
}

// Where the window starts, given where it started in the last frame. The
// cursor moves freely inside the window, and the window moves only when the
// cursor comes within `margin` rows of an edge. A margin wider than half the
// window would have the two edges fight, so it is cut to that.
fn window(offset: usize, cursor: usize, room: usize, total: usize, margin: usize) -> usize {
	if room == 0 || total <= room {
		return 0;
	}
	let margin = margin.min((room - 1) / 2);
	offset
		.min(cursor.saturating_sub(margin))
		.max((cursor + margin + 1).saturating_sub(room))
		.min(total - room)
}

// The header line. The first of these that holds is drawn: a name being
// typed, the delete question, a find, an open page, and the top page.
fn header(state: &State, total: usize, found: usize, cfg: &Settings, room: usize) -> Line<'static> {
	let (sym, colors) = (&cfg.symbols, &cfg.colors);
	let page = state.page();
	let title = Style::new().fg(colors.list_bar_selected).bold();
	let muted = Style::new().fg(colors.list_muted);
	let esc = Span::styled("  Esc", muted);
	Line::from(match (&state.prompt, &page.kind) {
		(Some(Prompt::Name { text, at, .. }), _) => {
			let (mut before, after) = text.split_at(byte(text, *at));
			// A name too long for the line scrolls. Characters leave at the
			// left until the cursor is on the line.
			let room = room.saturating_sub(width("name: ") + width(&sym.cursor));
			while width(before) > room {
				before = &before[before.chars().next().map_or(0, char::len_utf8)..];
			}
			let text = format!("{before}{}{after}", sym.cursor);
			vec![Span::styled("name: ", title), Span::raw(text)]
		}
		(Some(Prompt::Delete(name)), _) => vec![Span::raw(format!("delete {name}? y/n"))],
		(prompt, _) if prompt.is_some() || !page.find.is_empty() => {
			let count = Span::styled(format!("  {found} of {total}"), muted);
			let find = vec![
				Span::styled("find: ", title),
				Span::raw(page.find.clone()),
				count,
			];
			// Esc is offered once the find is kept. While it is typed, Esc
			// is one more key of the prompt.
			find.into_iter()
				.chain(prompt.is_none().then_some(esc))
				.collect()
		}
		(_, Kind::Top) => {
			let count = format!(" {} {total}", sym.separator);
			vec![Span::styled("playlists", title), Span::styled(count, muted)]
		}
		(_, kind) => {
			let name = match kind {
				Kind::Tracks(Some(name)) => name,
				Kind::Tracks(None) => LIBRARY,
				_ => "add to",
			};
			let back = Style::new().fg(colors.list_bar_selected);
			vec![
				Span::styled(format!("{} ", sym.back), back),
				Span::styled(cut(name, room.saturating_sub(8), cfg), title),
				esc,
			]
		}
	})
}

/// Draws the showing page: the header line, a blank row, and the list under
/// them, with a scrollbar when the list is longer than its rows.
pub fn draw(state: &State, shared: &Shared, cfg: &Settings, area: Rect, buf: &mut Buffer) {
	let (sym, colors) = (&cfg.symbols, &cfg.colors);
	let page = state.page();
	let rows = rows(&page.kind, shared);
	let shown = rows.shown(shared, &page.find);
	let total = shown.len();
	header(state, rows.len(), total, cfg, area.width.into()).render(area, buf);

	let list = Rect {
		y: area.y.saturating_add(2),
		height: area.height.saturating_sub(2),
		..area
	};
	let room = usize::from(list.height);
	state.room.set(room);
	if room == 0 {
		return;
	}
	let muted = Style::new().fg(colors.list_muted);
	if total == 0 {
		let text = match page.find.is_empty() {
			true => "(empty)",
			false => "no matches",
		};
		return Line::styled(text, muted).render(list, buf);
	}

	// The window works in shown rows, and the cursor is a place in all of
	// them. The selection is drawn whether or not the pane has the focus.
	let at = shown.iter().position(|&i| i == page.cursor).unwrap_or(0);
	let offset = window(
		state.offset.get(),
		at,
		room,
		total,
		cfg.list.scrolloff.into(),
	);
	state.offset.set(offset);
	// A list longer than its rows gives its last column to the scrollbar,
	// and one more cell keeps the text off it.
	let overflow = total > room && list.width > 2;
	let text = Rect {
		width: list.width - u16::from(overflow),
		..list
	};
	let max = usize::from(text.width).saturating_sub(overflow.into());
	for ((n, &i), row) in shown.iter().enumerate().skip(offset).zip(text.rows()) {
		if n == at {
			buf.set_style(row, Style::new().bg(colors.list_selected_bg));
		}
		rows.line(i, n == at, max, shared, cfg).render(row, buf);
	}
	if !overflow {
		return;
	}

	// The thumb is the window's share of the track, rounded up, and at least
	// one row. Its top is the offset's share of the travel, rounded to the
	// nearest row.
	let thumb = (room * room).div_ceil(total).clamp(1, room);
	let (travel, most) = (room - thumb, total - room);
	let top = (offset * travel + most / 2) / most;
	for (n, row) in list.rows().enumerate() {
		let (glyph, color) = match (top..top + thumb).contains(&n) {
			true => (&sym.scroll_thumb, colors.list_muted),
			false => (&sym.scroll_track, colors.list_bar),
		};
		let cell = Rect::new(list.right() - 1, row.y, 1, 1);
		Span::styled(glyph.as_str(), Style::new().fg(color)).render(cell, buf);
	}
}
