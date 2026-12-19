//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{io, sync::mpsc::Sender, thread};

use crossterm::event::{self, Event as Input};
use ratatui::DefaultTerminal;

use crate::app::Event;

/// Takes the terminal: raw mode and the alternate screen. ratatui's init
/// also installs the panic hook, which restores the terminal before a panic
/// prints.
pub fn init() -> io::Result<DefaultTerminal> {
	ratatui::try_init()
}

pub fn restore() {
	ratatui::restore();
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
