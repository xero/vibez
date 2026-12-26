//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{collections::HashMap, str::FromStr};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::{Deserialize, Deserializer, de::Error as _};

use crate::{
	app::{Action, Browse, Playback, Tag},
	screens::Screen,
	shell::{Dir, Lookup, Mode, Split},
};

const MODES: [Mode; 4] = [Mode::Normal, Mode::Focus, Mode::Resize, Mode::Move];

type Rows = HashMap<(Lookup, KeyCode, KeyModifiers), Action>;

/// The leader key, as `[keys] leader` spells it. A key that `shifts` holds
/// no shift here, because `forms` gives it both ways.
#[derive(Clone, Debug, PartialEq)]
pub struct Leader {
	code: KeyCode,
	mods: KeyModifiers,
}

// Whether a press of `code` can arrive with shift held and without. Windows
// reports a shifted character with shift held. Other systems report a
// capital letter that way too, and a shifted symbol bare. A capital typed
// under caps lock arrives bare on Windows. Which symbols are shifted depends
// on the keyboard, so every character counts except a lowercase letter,
// whose shifted form is another key. Crossterm reports back-tab with shift
// held on every system.
fn shifts(code: KeyCode) -> bool {
	match code {
		KeyCode::Char(c) => !c.is_lowercase(),
		code => code == KeyCode::BackTab,
	}
}

impl Leader {
	// Every form a press of the leader arrives in. Windows reports a
	// character typed with AltGr as one typed with ctrl and alt both held,
	// with shift or without. So a character with no ctrl and no alt of its
	// own arrives in those two forms too, and they count on every system.
	fn forms(&self) -> impl Iterator<Item = (KeyCode, KeyModifiers)> {
		let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
		let shifted = shifts(self.code).then_some(self.mods | KeyModifiers::SHIFT);
		let typed = matches!(self.code, KeyCode::Char(_)) && !self.mods.intersects(altgr);
		let both = typed.then_some([altgr, altgr | KeyModifiers::SHIFT]);
		let mods = [Some(self.mods), shifted].into_iter().flatten();
		let mods = mods.chain(both.into_iter().flatten());
		mods.map(|mods| (self.code, mods))
	}

	// The first table, in the order the tables are declared, that uses the
	// leader. A row for one of its forms would shadow the leader or be
	// shadowed by it, and a key from `taken` would stop reaching its screen.
	fn clash(&self) -> Option<Lookup> {
		let rows = Keymap::bound();
		let row = |&(table, code, mods): &(Lookup, KeyCode, KeyModifiers)| {
			self.forms()
				.any(|form| form == (code, mods))
				.then_some(table)
		};
		rows.keys().filter_map(row).chain(self.taken()).min()
	}

	// The table of the first screen whose `key` function takes the leader
	// with no row in the keymap. An open input takes the keys that edit its
	// text and the two that end it, and it reads them by their code alone,
	// so they count with any modifier held. The tag screen and the browser
	// each have an input. The browser's Delete question takes `y`, and `y`
	// with ctrl and alt is the same character there, because Windows
	// reports AltGr as the two together.
	fn taken(&self) -> Option<Lookup> {
		use KeyCode::{Backspace, Char, Enter, Esc, Left, Right};
		let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
		let screen = match self.code {
			Backspace | Left | Right | Enter | Esc => Screen::Metadata,
			Char('y') if self.mods.is_empty() || self.mods == altgr => Screen::Playlists,
			_ => return None,
		};
		Some(Lookup::Screen(screen))
	}

	// The key a press of the leader arrives as on macOS and Linux, spelled
	// as tmux spells it, when that is another key than the one spelled. A
	// terminal there sends ctrl with a character as one control byte, the
	// low five bits of the character's code, so a capital sends its small
	// letter's byte. `parse_event` in crossterm 0.29's
	// src/event/sys/unix/parse.rs reports that byte as Tab, as Enter, as
	// Esc, as space with ctrl, as a small letter with ctrl, or as a digit
	// from `4` to `7` with ctrl. Alt is an Esc sent first, and it stays on
	// every one of them but Esc, because two Escs are reported as one. So
	// alt with Esc arrives as Esc too.
	fn sent(&self) -> Option<String> {
		let c = match self.code {
			KeyCode::Esc if self.mods == KeyModifiers::ALT => return Some("Escape".into()),
			KeyCode::Char(c) if self.mods.contains(KeyModifiers::CONTROL) => c,
			_ => return None,
		};
		let (ctrl, key) = match c {
			'i' | 'I' => ("", "Tab".into()),
			'm' | 'M' => ("", "Enter".into()),
			'[' => return Some("Escape".into()),
			'@' => ("C-", "Space".into()),
			'\\'..='_' => ("C-", char::from(c as u8 - b'\\' + b'4').to_string()),
			'A'..='Z' => ("C-", c.to_ascii_lowercase().to_string()),
			_ => return None,
		};
		let alt = if self.mods.contains(KeyModifiers::ALT) {
			"M-"
		} else {
			""
		};
		Some(format!("{ctrl}{alt}{key}"))
	}

	// Why a press of the leader can't arrive as itself on macOS and Linux,
	// when `sent` names no key for it. `parse_event` reports ctrl with a
	// character for a small letter from `a` to `z`, a digit from `4` to `7`,
	// and space, and for no other. It reports the tab byte as Tab with no
	// ctrl, and `parse_csi` reports back-tab with shift alone. Neither can
	// say what a terminal sends for the leader, so no key is named.
	fn dead(&self) -> Option<&'static str> {
		if !self.mods.contains(KeyModifiers::CONTROL) {
			return None;
		}
		match self.code {
			KeyCode::Char('a'..='z' | '4'..='7' | ' ') => None,
			KeyCode::Char(_) => Some(
				"ctrl is reported with a small letter from a to z, a digit from 4 to 7, or Space only",
			),
			KeyCode::Tab | KeyCode::BackTab => Some("Tab and BTab are never reported with ctrl"),
			_ => None,
		}
	}

	// Whether a press of the leader arrives as no key on macOS and Linux.
	// The Esc that alt sends, with `[` or `O` after it, starts an escape
	// sequence, and `parse_event` holds it until the next key ends it.
	fn opens(&self) -> bool {
		self.mods == KeyModifiers::ALT && matches!(self.code, KeyCode::Char('[' | 'O'))
	}
}

impl Default for Leader {
	fn default() -> Self {
		Self {
			code: KeyCode::Char('w'),
			mods: KeyModifiers::CONTROL,
		}
	}
}

// tmux(1) §KEY BINDINGS. A key stands for itself, `C-` or `^` before it is
// ctrl, `M-` is alt, `S-` is shift, and the special keys have names. The page
// leaves three things open. Here a special key's name is only what the page
// writes before a parenthesis, a name or a character matches case for case,
// and `S-` goes on a name alone, because a shifted character is spelled as
// itself. A control character is no key, so it is refused.
fn spelled(text: &str) -> Option<Leader> {
	use KeyCode::{BackTab, Char};
	use KeyModifiers as Held;
	let prefixes = [
		("C-", Held::CONTROL),
		("^", Held::CONTROL),
		("M-", Held::ALT),
		("S-", Held::SHIFT),
	];
	let (mut rest, mut mods) = (text, Held::NONE);
	// A prefix has a key after it, so a lone `^` is the `^` key.
	while let Some((after, held)) = prefixes.iter().find_map(|(prefix, held)| {
		let after = rest.strip_prefix(prefix)?;
		(!after.is_empty()).then_some((after, *held))
	}) {
		(rest, mods) = (after, mods | held);
	}
	let mut chars = rest.chars();
	let code = match (chars.next()?, chars.next()) {
		(c, None) if !c.is_control() && !mods.contains(Held::SHIFT) => Char(c),
		(_, None) => return None,
		// Crossterm reports a shifted tab as back-tab.
		_ if rest == "Tab" && mods.contains(Held::SHIFT) => BackTab,
		_ => named(rest)?,
	};
	let mods = if shifts(code) {
		mods - Held::SHIFT
	} else {
		mods
	};
	Some(Leader { code, mods })
}

// The special key names of tmux(1) §KEY BINDINGS.
fn named(name: &str) -> Option<KeyCode> {
	use KeyCode::*;
	Some(match name {
		"Up" => Up,
		"Down" => Down,
		"Left" => Left,
		"Right" => Right,
		"BSpace" => Backspace,
		"BTab" => BackTab,
		"DC" => Delete,
		"End" => End,
		"Enter" => Enter,
		"Escape" => Esc,
		"Home" => Home,
		"IC" => Insert,
		"NPage" | "PageDown" | "PgDn" => PageDown,
		"PPage" | "PageUp" | "PgUp" => PageUp,
		"Space" => Char(' '),
		"Tab" => Tab,
		_ => F((1..=12).find(|n| name == format!("F{n}"))?),
	})
}

// A table's name in a load error.
fn place(table: Lookup) -> &'static str {
	match table {
		Lookup::Mode(Mode::Normal) => "normal mode",
		Lookup::Mode(Mode::Focus) => "focus mode",
		Lookup::Mode(Mode::Resize) => "resize mode",
		Lookup::Mode(Mode::Move) => "move mode",
		Lookup::Leader => "the leader's table",
		Lookup::Screen(Screen::NowPlaying) => "the now-playing screen",
		Lookup::Screen(Screen::Metadata) => "the track metadata screen",
		Lookup::Screen(Screen::Playlists) => "the playlist browser",
		Lookup::Screen(Screen::Synesthesia) => "the Synesthesia screen",
		Lookup::Screen(Screen::AlbumArt) => "the album art screen",
	}
}

impl FromStr for Leader {
	type Err = String;

	/// Reads a leader as tmux spells a key. A key that is spelled wrong is
	/// an error, and so is one that a keymap table binds or a screen takes
	/// with no row. A ctrl or alt key that macOS and Linux report as another
	/// key, or as none, could never be pressed there, so it is an error. It
	/// names the key it arrives as, where `sent` knows that key.
	fn from_str(text: &str) -> Result<Self, String> {
		let leader = spelled(text).ok_or_else(|| {
			format!("{text:?} is no key as tmux spells one, such as \"C-w\", \"M-a\", or \"~\"")
		})?;
		if leader.opens() {
			return Err(format!(
				"{text:?} arrives as no key on macOS and Linux, where it starts an escape sequence"
			));
		}
		if let Some(sent) = leader.sent() {
			let fix = match sent.parse::<Self>() {
				Ok(_) => "so spell the leader that way".into(),
				Err(why) => format!("and {why}"),
			};
			return Err(format!(
				"{text:?} arrives as {sent:?} on macOS and Linux, {fix}"
			));
		}
		if let Some(why) = leader.dead() {
			return Err(format!(
				"{text:?} arrives as another key or as none on macOS and Linux, where {why}"
			));
		}
		match leader.clash() {
			Some(table) => Err(format!("{text:?} is already a key in {}", place(table))),
			None => Ok(leader),
		}
	}
}

impl<'de> Deserialize<'de> for Leader {
	fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
		let text = String::deserialize(from)?;
		text.parse().map_err(D::Error::custom)
	}
}

/// A table from a lookup table and a key to an action. The settings file
/// picks the leader, and every other row is hardcoded for now.
pub struct Keymap(Rows);

impl Keymap {
	/// The keymap with `leader` as the leader in every mode.
	pub fn new(leader: &Leader) -> Self {
		let mut map = Self::bound();
		for mode in MODES.map(Lookup::Mode) {
			for (code, mods) in leader.forms() {
				map.insert((mode, code, mods), Action::Leader);
			}
		}
		Self(map)
	}

	/// The action of `key` in `table`. Under caps lock, Windows reports ctrl
	/// with a letter as the capital with ctrl held and no shift, because
	/// `get_char_for_key` in crossterm 0.29's src/event/sys/windows/parse.rs
	/// sets the case from shift and caps lock together, whatever else is
	/// held. So such a capital with no row is looked up again as its small
	/// letter. The key as reported comes first, because a capital with ctrl
	/// and alt held can be a leader typed with AltGr.
	pub fn get(&self, table: Lookup, key: KeyEvent) -> Option<Action> {
		let row = |code| self.0.get(&(table, code, key.modifiers)).cloned();
		let caps = key.modifiers.contains(KeyModifiers::CONTROL)
			&& !key.modifiers.contains(KeyModifiers::SHIFT);
		let small = || match key.code {
			KeyCode::Char(c) if caps && c.is_uppercase() => {
				let mut small = c.to_lowercase();
				small.next().filter(|_| small.next().is_none())
			}
			_ => None,
		};
		row(key.code).or_else(|| small().map(KeyCode::Char).and_then(row))
	}

	// Every row but the leader's.
	fn bound() -> Rows {
		use KeyCode::{Char, Down, End, Enter, Esc, Home, Left, PageDown, PageUp, Right, Up};
		let (plain, ctrl, shift) = (
			KeyModifiers::NONE,
			KeyModifiers::CONTROL,
			KeyModifiers::SHIFT,
		);
		let mut map = HashMap::new();

		// ctrl-c quits from every table.
		map.insert((Lookup::Leader, Char('c'), ctrl), Action::Quit);
		for mode in MODES.map(Lookup::Mode) {
			map.insert((mode, Char('c'), ctrl), Action::Quit);
		}

		// Esc has no row here. A key with no row only ends the leader's
		// lookup, and that is all Esc has to do.
		for (key, action) in [
			('f', Action::Mode(Mode::Focus)),
			('r', Action::Mode(Mode::Resize)),
			('m', Action::Mode(Mode::Move)),
			('s', Action::Split(Split::Rows)),
			('v', Action::Split(Split::Cols)),
			('x', Action::Close),
			('n', Action::NextScreen),
			('p', Action::PrevScreen),
			('q', Action::Quit),
		] {
			map.insert((Lookup::Leader, Char(key), plain), action);
		}

		for (mode, act) in [
			(Mode::Focus, Action::Focus as fn(Dir) -> Action),
			(Mode::Resize, Action::Resize),
			(Mode::Move, Action::Move),
		] {
			let mode = Lookup::Mode(mode);
			map.insert((mode, Esc, plain), Action::Mode(Mode::Normal));
			for (letter, arrow, dir) in [
				('h', Left, Dir::Left),
				('j', Down, Dir::Down),
				('k', Up, Dir::Up),
				('l', Right, Dir::Right),
			] {
				map.insert((mode, Char(letter), plain), act(dir));
				map.insert((mode, arrow, plain), act(dir));
			}
		}

		// The now-playing screen's own keys. Windows reports `+` with shift
		// held, and other systems report it bare.
		for (key, mods, action) in [
			(Char(' '), plain, Playback::Toggle),
			(Char('s'), plain, Playback::Stop),
			(Char('h'), plain, Playback::Rewind),
			(Left, plain, Playback::Rewind),
			(Char('l'), plain, Playback::Forward),
			(Right, plain, Playback::Forward),
			(Char('n'), plain, Playback::Next),
			(Char('p'), plain, Playback::Previous),
			(Char('+'), plain, Playback::VolumeUp),
			(Char('+'), shift, Playback::VolumeUp),
			(Char('='), plain, Playback::VolumeUp),
			(Char('-'), plain, Playback::VolumeDown),
		] {
			let table = Lookup::Screen(Screen::NowPlaying);
			map.insert((table, key, mods), Action::Playback(action));
		}

		// The playlist browser's own keys. A capital letter and `/` each get
		// a second row with shift, because some systems report it held. `J`
		// and `K` have no arrow of their own, so shift with Down or Up is
		// their arrow twin.
		for (key, mods, action) in [
			(Char('j'), plain, Browse::Down),
			(Down, plain, Browse::Down),
			(Char('k'), plain, Browse::Up),
			(Up, plain, Browse::Up),
			(Char('g'), plain, Browse::First),
			(Home, plain, Browse::First),
			(Char('G'), plain, Browse::Last),
			(Char('G'), shift, Browse::Last),
			(End, plain, Browse::Last),
			(PageUp, plain, Browse::PageUp),
			(PageDown, plain, Browse::PageDown),
			(Enter, plain, Browse::Open),
			(Char('l'), plain, Browse::Open),
			(Right, plain, Browse::Open),
			(Esc, plain, Browse::Back),
			(Char('h'), plain, Browse::Back),
			(Left, plain, Browse::Back),
			(Char('/'), plain, Browse::Find),
			(Char('/'), shift, Browse::Find),
			(Char('n'), plain, Browse::New),
			(Char('r'), plain, Browse::Rename),
			(Char('d'), plain, Browse::Delete),
			(Char('a'), plain, Browse::Add),
			(Char('J'), plain, Browse::MoveDown),
			(Char('J'), shift, Browse::MoveDown),
			(Down, shift, Browse::MoveDown),
			(Char('K'), plain, Browse::MoveUp),
			(Char('K'), shift, Browse::MoveUp),
			(Up, shift, Browse::MoveUp),
		] {
			let table = Lookup::Screen(Screen::Playlists);
			map.insert((table, key, mods), Action::Browse(action));
		}

		// The tag screen's own keys.
		for (key, action) in [
			(Char('j'), Tag::Down),
			(Down, Tag::Down),
			(Char('k'), Tag::Up),
			(Up, Tag::Up),
			(Enter, Tag::Open),
			(Char('w'), Tag::Save),
			(Char('u'), Tag::Drop),
		] {
			let table = Lookup::Screen(Screen::Metadata);
			map.insert((table, key, plain), Action::Tag(action));
		}

		// The album art screen's own keys. `M` gets a second row with shift,
		// as the browser's capital letters do.
		for (key, mods, action) in [
			(Char('m'), plain, Action::NextStyle),
			(Char('M'), plain, Action::PrevStyle),
			(Char('M'), shift, Action::PrevStyle),
		] {
			map.insert((Lookup::Screen(Screen::AlbumArt), key, mods), action);
		}

		// Synesthesia's own keys. Its arrows step what its letters step, with
		// Down and Up on the style and Right and Left on the mode. `M` and
		// `V` each get a second row with shift.
		for (key, mods, action) in [
			(Char('m'), plain, Action::NextStyle),
			(Down, plain, Action::NextStyle),
			(Char('M'), plain, Action::PrevStyle),
			(Char('M'), shift, Action::PrevStyle),
			(Up, plain, Action::PrevStyle),
			(Char('v'), plain, Action::NextVisual),
			(Right, plain, Action::NextVisual),
			(Char('V'), plain, Action::PrevVisual),
			(Char('V'), shift, Action::PrevVisual),
			(Left, plain, Action::PrevVisual),
			(Char('o'), plain, Action::Flip),
		] {
			map.insert((Lookup::Screen(Screen::Synesthesia), key, mods), action);
		}
		map
	}
}

impl Default for Keymap {
	fn default() -> Self {
		Self::new(&Leader::default())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	// Every direction key has its arrow twin. The test sits beside the table
	// so it reads every row of every table, and a table added later is
	// covered with no change here.
	#[test]
	fn arrow_twins() {
		let Keymap(map) = Keymap::default();
		let (plain, shift) = (KeyModifiers::NONE, KeyModifiers::SHIFT);
		for ((table, key, mods), action) in &map {
			// A capital letter has a row with shift and a row without.
			let twin = match key {
				KeyCode::Char('h') if *mods == plain => (KeyCode::Left, plain),
				KeyCode::Char('j') if *mods == plain => (KeyCode::Down, plain),
				KeyCode::Char('k') if *mods == plain => (KeyCode::Up, plain),
				KeyCode::Char('l') if *mods == plain => (KeyCode::Right, plain),
				KeyCode::Char('J') if shift.contains(*mods) => (KeyCode::Down, shift),
				KeyCode::Char('K') if shift.contains(*mods) => (KeyCode::Up, shift),
				_ => continue,
			};
			let bound = map.get(&(*table, twin.0, twin.1));
			assert_eq!(bound, Some(action), "{table:?} {key:?} {twin:?}");
		}
	}
}
