//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	cell::Cell,
	io,
	panic::{self, PanicHookInfo, UnwindSafe},
	process,
	sync::{
		Mutex, MutexGuard, OnceLock, PoisonError,
		atomic::{AtomicBool, Ordering::Relaxed},
		mpsc::Sender,
	},
	thread,
};

use crossterm::{
	cursor,
	event::{self, Event as Input},
	terminal::{EnterAlternateScreen, enable_raw_mode, is_raw_mode_enabled},
};
use ratatui::{DefaultTerminal, Frame, Terminal, backend::CrosstermBackend};

use crate::app::Event;

thread_local! {
	// Set on a thread while a guarded read runs there.
	static GUARDED: Cell<bool> = const { Cell::new(false) };
	// Set on a thread from the panic of a guarded read there until the guard
	// has caught it.
	static UNWINDING: Cell<bool> = const { Cell::new(false) };
	// Set on a thread while it holds the terminal lock.
	static HELD: Cell<bool> = const { Cell::new(false) };
}

// Set while vibez holds the terminal, from before the first step of taking
// it until after the last step of giving it back.
static TAKEN: AtomicBool = AtomicBool::new(false);

// The terminal lock. Everything that writes to the terminal or changes its
// mode runs under it: the setup, each frame, the restore, and the hook's
// restore. The hook never lets go of it, so nothing follows its restore.
static LOCK: Mutex<()> = Mutex::new(());

// The terminal lock, held by the thread that made this.
struct Held {
	_lock: MutexGuard<'static, ()>,
}

impl Held {
	// Waits for the lock. The thread must not hold it already.
	fn wait() -> Self {
		// The lock guards no data, so one that a panic poisoned is as good
		// as new.
		let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
		HELD.set(true);
		Self { _lock }
	}
}

impl Drop for Held {
	fn drop(&mut self) {
		HELD.set(false);
	}
}

type Hook = Box<dyn Fn(&PanicHookInfo<'_>) + Sync + Send>;

// The hook that was current at the first call of `hook`. It prints a panic's
// message.
static PRINT: OnceLock<Hook> = OnceLock::new();

/// Runs one read of a file, and catches a panic inside it. The answer is the
/// read's own, and there is none when the read panicked. The panic hook runs
/// before the unwind does, so a catch alone would still lose the terminal.
/// The read's thread is marked for as long as the read runs, and the hook
/// leaves a marked thread's panic alone. It works the same on any thread.
///
/// The guard catches one panic. A drop that panics while that one unwinds
/// aborts the process, and the hook answers for it.
pub fn guard<T>(read: impl FnOnce() -> T + UnwindSafe) -> Option<T> {
	// A guard inside a drop of an unwinding read starts with no panic of its
	// own, so the second mark comes down for as long as it runs.
	let was = (GUARDED.replace(true), UNWINDING.replace(false));
	let out = panic::catch_unwind(read);
	GUARDED.set(was.0);
	UNWINDING.set(was.1);
	out.ok()
}

/// Installs vibez's panic hook, in place of the hook that is current. The
/// hook covers every thread. A panic inside `guard` gets no restore and no
/// message, because the read's caller answers for it and a message would
/// land on top of the frame. Any other panic ends vibez: the hook restores
/// the terminal when vibez holds it, prints the panic's message, and exits
/// with status 101, the status Rust gives a program that a panic ends. A
/// panic that ended its thread alone would leave the loop drawing on a
/// terminal that is no longer taken. The restore shows the cursor too,
/// because every frame hides it and the exit drops nothing, so the terminal
/// handle never gets to show it.
///
/// The hook takes the terminal lock before it looks at the terminal, and it
/// still holds the lock when the process ends. A frame that is being drawn
/// ends first, a setup that is running finishes first, and nothing reaches
/// the terminal after the restore. A panic on the thread that holds the
/// lock, such as one inside a draw, can't wait for it, so there the hook
/// restores at once. That thread writes nothing more, and the lock stays
/// held.
///
/// A guarded read's panic can meet a second one, from a drop that panics
/// while the first unwinds. No guard can catch that one, because Rust aborts
/// a thread that panics while it unwinds. The hook can't ask Rust whether
/// the thread is unwinding, so it takes a marked thread's second panic for
/// one. It restores the terminal and prints the message as for any other
/// panic, and then it aborts.
///
/// The first call keeps the hook it replaces, Rust's own, to print the
/// message. A later call puts vibez's hook back and drops the one on top of
/// it.
pub fn hook() {
	PRINT.get_or_init(panic::take_hook);
	panic::set_hook(Box::new(|info| {
		let guarded = GUARDED.get();
		if guarded && !UNWINDING.replace(true) {
			return;
		}
		let _held = (!HELD.get()).then(Held::wait);
		leave();
		if let Some(print) = PRINT.get() {
			print(info);
		}
		if guarded {
			process::abort();
		}
		process::exit(101);
	}));
}

/// Takes the terminal: raw mode and the alternate screen. A setup that fails
/// part way is undone before the error returns. On macOS and Linux the
/// terminal's bracketed paste goes on last, after the setup that can fail,
/// so a failed setup has none to turn off.
///
/// The steps are the ones ratatui's own init runs, made here because that
/// init first puts a panic hook of its own over vibez's. Its hook restores
/// the terminal on every panic, a guarded one included.
///
/// The whole setup runs under the terminal lock, so the hook restores before
/// the first step or after the last one, and never between two.
pub fn init() -> io::Result<DefaultTerminal> {
	let _held = Held::wait();
	// With no hook from ratatui, vibez's hook is all that undoes the setup
	// for a panic that ends vibez part way through it, so the mark goes up
	// before the first step.
	TAKEN.store(true, Relaxed);
	let terminal = take().inspect_err(|_| {
		// Raw mode is taken first, so with it off there is nothing to undo.
		// An error from the undo is dropped, so the caller prints one
		// error, the setup's.
		if is_raw_mode_enabled().unwrap_or(false) {
			let _ = ratatui::try_restore();
		}
		TAKEN.store(false, Relaxed);
	})?;
	#[cfg(unix)]
	paste_on();
	Ok(terminal)
}

fn take() -> io::Result<DefaultTerminal> {
	enable_raw_mode()?;
	crossterm::execute!(io::stdout(), EnterAlternateScreen)?;
	Terminal::new(CrosstermBackend::new(io::stdout()))
}

/// Draws one frame under the terminal lock, so no part of it lands on a
/// terminal that the hook has given back.
pub fn draw(terminal: &mut DefaultTerminal, frame: impl FnOnce(&mut Frame)) -> io::Result<()> {
	let _held = Held::wait();
	terminal.draw(frame).map(|_| ())
}

/// Gives the terminal back when the loop ends. It takes the handle, whose
/// drop writes to the terminal, so that write comes under the terminal lock
/// with the rest and none can follow.
pub fn restore(terminal: DefaultTerminal) {
	let _held = Held::wait();
	drop(terminal);
	leave();
}

// Puts the terminal back as vibez found it, when vibez holds it. The caller
// holds the terminal lock. The cursor is shown here, because the hook has no
// handle to drop. The mark comes down last, so a panic on this thread part
// way through runs every step again.
fn leave() {
	if !TAKEN.load(Relaxed) {
		return;
	}
	#[cfg(unix)]
	paste_off();
	ratatui::restore();
	let _ = crossterm::execute!(io::stdout(), cursor::Show);
	TAKEN.store(false, Relaxed);
}

/// Turns on the terminal's bracketed paste, so a paste arrives as one event.
/// Without it a paste arrives as keys, and a pasted line break is Enter.
/// Windows keeps the mode off, because crossterm's Windows input reads
/// console records and never makes a paste event, so a paste arrives as keys
/// there.
#[cfg(unix)]
fn paste_on() {
	// A terminal that won't take the mode still runs vibez, so the error is
	// dropped.
	let _ = crossterm::execute!(io::stdout(), event::EnableBracketedPaste);
}

// The quit key, a signal, a loop that ends in an error, and a panic that ends
// vibez all come through here. ratatui's restore puts back raw mode and the
// alternate screen and no more, so this runs before it. An error is dropped,
// because there is nothing left to do with it.
#[cfg(unix)]
fn paste_off() {
	let _ = crossterm::execute!(io::stdout(), event::DisableBracketedPaste);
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
				Ok(Input::Paste(text)) => Event::Paste(text),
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
