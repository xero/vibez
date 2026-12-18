//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	sync::mpsc::{self, Receiver, RecvTimeoutError},
	time::Instant,
};

use anyhow::{Context, Result, bail};
use crossterm::event::{KeyEvent, KeyEventKind};
use ratatui::DefaultTerminal;

use crate::{
	config::{Keymap, Settings},
	screens::View,
	shell::{self, Dir, Lookup, Mode, Shell, Split},
	term,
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

/// Runs the TUI until the user quits. Nothing here needs the main thread.
pub fn run(settings: Settings) -> Result<()> {
	let (tx, rx) = mpsc::channel();
	let mut terminal = term::init().context("can't take the terminal")?;
	term::input(tx);
	let out = App::new(settings).run(&mut terminal, &rx);
	term::restore();
	out
}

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

	// The one loop. It alone changes state, and it alone asks for a draw.
	fn run(&mut self, terminal: &mut DefaultTerminal, events: &Receiver<Event>) -> Result<()> {
		const GONE: &str = "the input thread stopped";
		while !self.quit {
			let now = Instant::now();
			terminal.draw(|frame| {
				shell::draw(&mut self.shell, &self.shared, &self.settings, frame, now)
			})?;
			// Sleep until the frame changes on its own. With nothing pending
			// that is forever, so an idle vibez does no work.
			let event = match self.shell.deadline(&self.settings, now) {
				Some(at) => match events.recv_timeout(at.saturating_duration_since(Instant::now()))
				{
					Ok(event) => Some(event),
					Err(RecvTimeoutError::Timeout) => None,
					Err(RecvTimeoutError::Disconnected) => bail!(GONE),
				},
				None => Some(events.recv().context(GONE)?),
			};
			if let Some(event) = event {
				self.update(event, Instant::now());
			}
		}
		Ok(())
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
