//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::Span;

/// One line of typed text, and the cursor's place in it, counted in
/// characters.
#[derive(Default)]
pub struct Input {
	text: String,
	at: usize,
}

/// The character a key types, when it types one. A character typed with ctrl
/// or alt held isn't text. With both held it is, because Windows reports
/// AltGr as the two together. A control character is never text, whatever
/// the terminal reports it as.
pub fn typed(key: KeyEvent) -> Option<char> {
	let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
	let held = key.modifiers - KeyModifiers::SHIFT;
	match key.code {
		KeyCode::Char(c) if (held.is_empty() || held == altgr) && !c.is_control() => Some(c),
		_ => None,
	}
}

/// A paste as one line of text. A line break at the start or the end is
/// dropped, and each run of them inside becomes one space, so no pasted
/// break is ever Enter. Unicode's line separator and paragraph separator are
/// line breaks too. A tab becomes a space, and every other control character
/// is dropped.
pub fn pasted(text: &str) -> String {
	// U+2028 and U+2029 are the two separators. Neither is a control
	// character, so the filter below would keep them.
	const BREAKS: [char; 4] = ['\r', '\n', '\u{2028}', '\u{2029}'];
	let other = |c: char| c.is_control() && !matches!(c, '\r' | '\n' | '\t');
	let text = text.replace(other, "").replace('\t', " ");
	let lines = text.split(BREAKS).filter(|line| !line.is_empty());
	lines.collect::<Vec<_>>().join(" ")
}

fn byte(text: &str, at: usize) -> usize {
	text.char_indices().nth(at).map_or(text.len(), |(i, _)| i)
}

// Text is measured in terminal cells, so a wide character counts as the two
// cells it takes.
fn width(text: &str) -> usize {
	Span::raw(text).width()
}

impl Input {
	/// An input that starts with `text` in place and the cursor after it.
	pub fn new(text: String) -> Self {
		let at = text.chars().count();
		Self { text, at }
	}

	pub fn text(&self) -> &str {
		&self.text
	}

	/// The character before the cursor, when the cursor isn't at the start.
	pub fn before(&self) -> Option<char> {
		self.text[..byte(&self.text, self.at)].chars().next_back()
	}

	/// Takes a key that types a character, moves the cursor, or deletes the
	/// character before it. Any other key does nothing here, so Enter and Esc
	/// are the caller's.
	pub fn key(&mut self, key: KeyEvent) {
		let (text, at) = (&mut self.text, &mut self.at);
		match (key.code, typed(key)) {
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
			_ => {}
		}
	}

	/// Puts `text` in at the cursor and the cursor after it, where typing it
	/// would.
	pub fn insert(&mut self, text: &str) {
		self.text.insert_str(byte(&self.text, self.at), text);
		self.at += text.chars().count();
	}

	/// The text with the `cursor` glyph at the cursor's place, for a line of
	/// `room` cells. A text too long for the line scrolls. Characters leave
	/// at the left until the cursor is on the line.
	pub fn line(&self, room: usize, cursor: &str) -> String {
		let (mut before, after) = self.text.split_at(byte(&self.text, self.at));
		let room = room.saturating_sub(width(cursor));
		while width(before) > room {
			before = &before[before.chars().next().map_or(0, char::len_utf8)..];
		}
		format!("{before}{cursor}{after}")
	}
}
