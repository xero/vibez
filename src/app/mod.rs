//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	path::PathBuf,
	sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
	time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use crossterm::event::{KeyEvent, KeyEventKind};
use ratatui::DefaultTerminal;

use crate::{
	config::{Keymap, Settings},
	model::Track,
	player::{self, Command, Output, State},
	screens::View,
	shell::{self, Dir, Lookup, Mode, Shell, Split},
	term,
};

/// Everything the loop wakes for. One channel carries them all.
#[derive(Clone, Debug)]
pub enum Event {
	Key(KeyEvent),
	/// The terminal changed size. The next draw reads the new size itself.
	Resize,
	Player(player::Event),
	/// A signal asked vibez to end.
	Quit,
	/// The input thread stopped. The player holds a sender too, so the
	/// channel no longer closes when that thread does.
	Hangup,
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
	Playback(Playback),
}

/// What a playback key asks of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
	/// Play, or pause while a track plays.
	Toggle,
	Stop,
	Rewind,
	Forward,
	Next,
	Previous,
	VolumeUp,
	VolumeDown,
}

/// The data every screen reads and no screen changes. `App` fills it from
/// the player's events.
#[derive(Default)]
pub struct Shared {
	/// The queue the player was given, and the current track's place in it.
	pub queue: Vec<PathBuf>,
	pub at: usize,
	pub track: Option<Track>,
	pub state: State,
	pub position: Duration,
	/// From 0 to 1.
	pub volume: f32,
	/// The player has no sound device. Once set it stays set.
	pub silent: bool,
}

/// Starts the player with `queue`, stopped on its first track, and runs the
/// TUI until the user quits. Nothing here needs the main thread.
pub fn run(settings: Settings, queue: Vec<PathBuf>) -> Result<()> {
	let (tx, rx) = mpsc::channel();
	let mut app = App::new(settings);
	// The player comes first. Opening the sound device can print, and that
	// has to land before the terminal is taken.
	let events = tx.clone();
	let player = player::spawn(Output::Default, move |event| {
		let _ = events.send(Event::Player(event));
	});
	app.load(player, queue);
	// From here SIGTERM and SIGINT quit through the loop. Until the device
	// is open they keep their default action, so ctrl-c still ends a start
	// that hangs.
	#[cfg(unix)]
	term::signals(tx.clone());
	let mut terminal = term::init().context("can't take the terminal")?;
	term::input(tx);
	let out = app.run(&mut terminal, &rx);
	term::restore();
	out
}

pub struct App {
	pub settings: Settings,
	pub shared: Shared,
	pub shell: Shell,
	keymap: Keymap,
	/// The sender of the player's commands. There is none until `load`.
	player: Option<Sender<Command>>,
	quit: bool,
}

impl App {
	pub fn new(settings: Settings) -> Self {
		Self {
			settings,
			shared: Shared::default(),
			shell: Shell::default(),
			keymap: Keymap::default(),
			player: None,
			quit: false,
		}
	}

	/// Takes the player's command sender and hands the player its queue.
	pub fn load(&mut self, player: Sender<Command>, queue: Vec<PathBuf>) {
		self.player = Some(player);
		self.shared.queue = queue.clone();
		self.send(Command::Load(queue));
	}

	// A player that is gone has nobody to tell, so a failed send is dropped.
	fn send(&self, command: Command) {
		if let Some(player) = &self.player {
			let _ = player.send(command);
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
			match event {
				Some(Event::Hangup) => bail!(GONE),
				Some(event) => self.update(event, Instant::now()),
				None => {}
			}
		}
		Ok(())
	}

	pub fn update(&mut self, event: Event, now: Instant) {
		let key = match event {
			Event::Key(key) => key,
			Event::Player(event) => return self.hear(event, now),
			Event::Quit => return self.apply(Action::Quit, now),
			Event::Resize | Event::Hangup => return,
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

	// The one place the player's events change what the screens read. An
	// error changes none of it and goes to the alert.
	fn hear(&mut self, event: player::Event, now: Instant) {
		let shared = &mut self.shared;
		match event {
			// The tags are read when a track becomes current, and not for
			// every file in the queue at the start.
			player::Event::Track(at) => {
				shared.at = at;
				shared.track = shared.queue.get(at).map(|path| Track::read(path));
			}
			player::Event::State(state) => shared.state = state,
			player::Event::Position(at) => shared.position = at,
			player::Event::Volume(volume) => shared.volume = volume,
			player::Event::NoDevice => shared.silent = true,
			player::Event::Error(error) => {
				self.shell.flash(&error, self.settings.alert.error_ms, now);
			}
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
			Action::Playback(key) => self.send(match key {
				Playback::Toggle if self.shared.state == State::Playing => Command::Pause,
				Playback::Toggle => Command::Play,
				Playback::Stop => Command::Stop,
				Playback::Rewind => Command::Rewind,
				Playback::Forward => Command::Forward,
				Playback::Next => Command::Next,
				Playback::Previous => Command::Previous,
				Playback::VolumeUp => Command::VolumeUp,
				Playback::VolumeDown => Command::VolumeDown,
			}),
		}
	}
}
