//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::time::Instant;

use crossterm::event::{KeyEvent, KeyEventKind};

use crate::{
	config::{Keymap, Settings},
	screens::View,
	shell::{Dir, Lookup, Mode, Shell, Split},
};

/// Everything the loop wakes for. One channel carries them all.
#[derive(Clone, Copy, Debug)]
pub enum Event {
	Key(KeyEvent),
	/// The terminal changed size. The next draw reads the new size itself.
	Resize,
}

/// What a key asks for. Only `App` applies one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
	Quit,
	/// Look the next key up in the leader's table.
	Leader,
	Mode(Mode),
	Split(Split),
	Close,
	Focus(Dir),
	Move(Dir),
	Resize(Dir),
	NextScreen,
	PrevScreen,
}

/// The data every screen reads and no screen changes. Nothing fills it
/// before the player slice.
#[derive(Default)]
pub struct Shared;

pub struct App {
	pub settings: Settings,
	pub shared: Shared,
	pub shell: Shell,
	keymap: Keymap,
	quit: bool,
}

impl App {
	pub fn new(settings: Settings) -> Self {
		Self {
			settings,
			shared: Shared,
			shell: Shell::default(),
			keymap: Keymap::default(),
			quit: false,
		}
	}

	pub fn quit(&self) -> bool {
		self.quit
	}

	pub fn update(&mut self, event: Event, now: Instant) {
		let Event::Key(key) = event else {
			return;
		};
		// Windows reports a release for every press, so only presses act.
		if key.kind != KeyEventKind::Press {
			return;
		}
		let normal = self.shell.table() == Lookup::Mode(Mode::Normal);
		match self.shell.lookup(&self.keymap, key) {
			Some(action) => self.apply(action, now),
			// In normal mode a key with no binding belongs to the focused
			// pane's screen.
			None if normal => {
				let asked = self
					.shell
					.panes
					.focused_mut()
					.map(|view| view.key(&self.shared, key));
				for action in asked.unwrap_or_default() {
					self.apply(action, now);
				}
			}
			None => {}
		}
	}

	fn apply(&mut self, action: Action, now: Instant) {
		let panes = &mut self.shell.panes;
		match action {
			Action::Quit => self.quit = true,
			Action::Leader => self.shell.lead(),
			Action::Mode(mode) => self.shell.set_mode(mode, &self.settings, now),
			Action::Split(how) => panes.split(how, |from| View::new(from.screen)),
			Action::Close => panes.close(),
			Action::Focus(dir) => panes.focus(dir),
			Action::Move(dir) => panes.swap(dir),
			Action::Resize(dir) => panes.resize(dir),
			Action::NextScreen | Action::PrevScreen => {
				if let Some(view) = panes.focused_mut() {
					view.screen = view.screen.step(action == Action::NextScreen);
				}
			}
		}
	}
}
