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
	app::{Action, Playback},
	screens::Screen,
	shell::{Dir, Lookup, Mode, Split},
};

/// A table from a lookup table and a key to an action. The defaults fill it
/// for now. The settings file fills the same type later.
pub struct Keymap(HashMap<(Lookup, KeyCode, KeyModifiers), Action>);

impl Keymap {
	pub fn get(&self, table: Lookup, key: KeyEvent) -> Option<Action> {
		self.0.get(&(table, key.code, key.modifiers)).copied()
	}
}

impl Default for Keymap {
	fn default() -> Self {
		use KeyCode::{Char, Down, Esc, Left, Right, Up};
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
		Self(map)
	}
}
