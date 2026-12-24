//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::{
	app::{Action, Browse, Playback, Tag},
	screens::Screen,
	shell::{Dir, Lookup, Mode, Split},
};

/// A table from a lookup table and a key to an action. The defaults fill it
/// for now. The settings file fills the same type later.
pub struct Keymap(HashMap<(Lookup, KeyCode, KeyModifiers), Action>);

impl Keymap {
	pub fn get(&self, table: Lookup, key: KeyEvent) -> Option<Action> {
		self.0.get(&(table, key.code, key.modifiers)).cloned()
	}
}

impl Default for Keymap {
	fn default() -> Self {
		use KeyCode::{Char, Down, End, Enter, Esc, Home, Left, PageDown, PageUp, Right, Up};
		let (plain, ctrl, shift) = (
			KeyModifiers::NONE,
			KeyModifiers::CONTROL,
			KeyModifiers::SHIFT,
		);
		let modes = [Mode::Normal, Mode::Focus, Mode::Resize, Mode::Move];
		let mut map = HashMap::new();

		// ctrl-c quits from every table, and ctrl-w is the leader in every mode.
		map.insert((Lookup::Leader, Char('c'), ctrl), Action::Quit);
		for mode in modes.map(Lookup::Mode) {
			map.insert((mode, Char('c'), ctrl), Action::Quit);
			map.insert((mode, Char('w'), ctrl), Action::Leader);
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
		Self(map)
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
