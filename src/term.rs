//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{io, sync::mpsc::Sender, thread};

use crossterm::{
	event::{self, Event as Input},
	terminal::is_raw_mode_enabled,
};
use ratatui::DefaultTerminal;

use crate::app::Event;

/// Takes the terminal: raw mode and the alternate screen. ratatui's init
/// also installs the panic hook, which restores the terminal before a panic
/// prints. A setup that fails part way is undone before the error returns.
pub fn init() -> io::Result<DefaultTerminal> {
	ratatui::try_init().inspect_err(|_| {
		// Raw mode is taken first, so with it off there is nothing to undo.
		// An error from the undo is dropped, so the caller prints one
		// error, the setup's.
		if is_raw_mode_enabled().unwrap_or(false) {
			let _ = ratatui::try_restore();
		}
	})
}

pub fn restore() {
	ratatui::restore();
}

/// Starts the thread that turns SIGTERM and SIGINT into the quit event, so
/// either one ends vibez the way the quit key does, with the terminal
/// restored. SIGHUP and SIGQUIT keep their default action, because a hangup
/// leaves no terminal to restore.
#[cfg(unix)]
pub fn signals(events: Sender<Event>) {
	use signal_hook::{
		consts::{SIGINT, SIGTERM},
		iterator::Signals,
	};
	// When the signals can't be taken, both keep their default action.
	let Ok(mut signals) = Signals::new([SIGINT, SIGTERM]) else {
		return;
	};
	thread::spawn(move || {
		for _ in signals.forever() {
			if events.send(Event::Quit).is_err() {
				break;
			}
		}
	});
}

/// Starts the input thread, which feeds the one event channel. It stops
/// when the loop hangs up or the terminal can't be read, and it tells the
/// loop about the second.
pub fn input(events: Sender<Event>) {
	thread::spawn(move || {
		loop {
			let event = match event::read() {
				Ok(Input::Key(key)) => Event::Key(key),
				Ok(Input::Resize(..)) => Event::Resize,
				Ok(_) => continue,
				Err(_) => Event::Hangup,
			};
			let last = matches!(event, Event::Hangup);
			if events.send(event).is_err() || last {
				break;
			}
		}
	});
}
