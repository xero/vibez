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
		LockResult, Mutex, MutexGuard, OnceLock, PoisonError,
		atomic::{AtomicBool, Ordering::Relaxed},
		mpsc::Sender,
	},
	thread,
	time::Duration,
};

use crossterm::{
	cursor,
	event::{self, Event as Input, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
	terminal::{EnterAlternateScreen, enable_raw_mode, is_raw_mode_enabled},
};
use ratatui::{DefaultTerminal, Frame, Terminal, backend::CrosstermBackend};

use crate::{app::Event, screens};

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

// Set once the hook or a second signal starts to end vibez. `draw` checks it
// before it waits for the terminal lock, and no frame gets past the check
// after that. A frame that is already past it can still be drawn, and then
// the lock comes free, however fast the loop draws.
static ENDING: AtomicBool = AtomicBool::new(false);

// The terminal lock, held by the thread that made this.
struct Held {
	_lock: MutexGuard<'static, ()>,
}

impl Held {
	// Marks the thread as the holder of `lock`. The lock guards no data, so
	// one that a panic poisoned is as good as new.
	fn new(lock: LockResult<MutexGuard<'static, ()>>) -> Self {
		HELD.set(true);
		Self {
			_lock: lock.unwrap_or_else(PoisonError::into_inner),
		}
	}

	// Waits for the lock. The thread must not hold it already.
	fn wait() -> Self {
		Self::new(LOCK.lock())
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
/// ends vibez, and the hook answers for it.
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
/// ends before the restore. So does one that is already past `draw`'s check
/// when the hook begins, which can still be drawn whole. No frame gets past
/// the check after that, a setup that is running finishes first, and nothing
/// reaches the terminal after the restore. A panic on the thread that holds
/// the lock, such as one inside a draw, can't wait for it, so there the hook
/// restores at once. That thread writes nothing more, and the lock stays
/// held.
///
/// A guarded read's panic can meet a second one, from a drop that panics
/// while the first unwinds. No guard can catch that one, because Rust aborts
/// a thread that panics while it unwinds. The hook can't ask Rust whether
/// the thread is unwinding, so it takes the second panic inside one guarded
/// read for such a drop. It ends vibez as it does for any other panic, with
/// the restore, the message, and status 101. The exit comes before Rust's
/// abort on purpose, so the system writes no crash report.
///
/// The first call keeps the hook it replaces, Rust's own, to print the
/// message. A later call puts vibez's hook back and drops the one on top of
/// it.
pub fn hook() {
	PRINT.get_or_init(panic::take_hook);
	panic::set_hook(Box::new(|info| {
		if GUARDED.get() && !UNWINDING.replace(true) {
			return;
		}
		ENDING.store(true, Relaxed);
		let _held = (!HELD.get()).then(Held::wait);
		leave();
		if let Some(print) = PRINT.get() {
			print(info);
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
/// terminal that the hook has given back. A call that comes once the hook or
/// a second signal has started to end vibez draws nothing and never returns.
pub fn draw(terminal: &mut DefaultTerminal, frame: impl FnOnce(&mut Frame)) -> io::Result<()> {
	while ENDING.load(Relaxed) {
		thread::park();
	}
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
// holds the terminal lock, or is the second signal's restore, which can't
// wait for it. The cursor is shown here, because the hook has no handle to
// drop. The mark comes down last, so a panic on this thread part way through
// runs every step again.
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
/// console records and never makes a paste event. The input thread makes
/// the paste itself there, by the rule on `step`.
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

/// Starts the thread that takes SIGTERM and SIGINT. The first one of either
/// becomes the quit event, so it ends vibez the way the quit key does, with
/// the terminal restored. The second one of either is for a vibez that the
/// first didn't end, such as one whose draw never returns. The thread then
/// restores the terminal itself and ends vibez by that signal's default
/// action, so the shell sees the status the signal gives a program that
/// doesn't take it. SIGHUP and SIGQUIT keep their default action, because a
/// hangup leaves no terminal to restore.
#[cfg(unix)]
pub fn signals(events: Sender<Event>) {
	use signal_hook::{
		consts::{SIGINT, SIGTERM},
		iterator::Signals,
		low_level::emulate_default_handler,
	};
	// When the signals can't be taken, both keep their default action.
	let Ok(mut signals) = Signals::new([SIGINT, SIGTERM]) else {
		return;
	};
	thread::spawn(move || {
		let mut signals = signals.forever();
		if signals.next().is_some() {
			// A loop that has hung up is already on its way out, and the
			// second signal still counts for it.
			let _ = events.send(Event::Quit);
		}
		if let Some(signal) = signals.next() {
			// Held until the process ends, so no frame follows the restore.
			let _held = rush();
			// signal-hook's emulation puts the default action back and
			// raises the signal on this thread. For these two signals it
			// never returns.
			let _ = emulate_default_handler(signal);
		}
	});
}

// The second signal's restore, on the signal thread. Neither of its waits is
// open ended, because the signal has to end vibez whatever the terminal
// does. No frame gets past `draw`'s check once `ENDING` is set, so the
// terminal lock comes free with the last frame that did. A draw that never
// returns holds the lock for good, so after `WAIT` the restore goes ahead
// without the lock, and part of that frame can then follow it. A terminal
// that takes no more writes never lets the restore end, so the restore runs
// on a thread of its own, and after `WAIT` the caller goes on without it and
// the terminal stays as it is. The lock comes back when this got it.
#[cfg(unix)]
fn rush() -> Option<Held> {
	use std::{
		sync::{TryLockError, mpsc},
		time::Instant,
	};
	const WAIT: Duration = Duration::from_millis(100);
	ENDING.store(true, Relaxed);
	let end = Instant::now() + WAIT;
	let held = loop {
		match LOCK.try_lock() {
			Err(TryLockError::WouldBlock) if Instant::now() < end => {
				thread::sleep(Duration::from_millis(1));
			}
			Err(TryLockError::WouldBlock) => break None,
			Ok(lock) => break Some(Held::new(Ok(lock))),
			Err(TryLockError::Poisoned(lock)) => break Some(Held::new(Err(lock))),
		}
	};
	let (done, wait) = mpsc::channel();
	// `thread::spawn` panics when the thread can't start, and the hook's
	// wait for the lock is open ended. A thread that can't start is taken
	// for a restore that didn't finish, so the signal still ends vibez.
	let restore = thread::Builder::new().spawn(move || {
		leave();
		let _ = done.send(());
	});
	if restore.is_ok() {
		let _ = wait.recv_timeout(WAIT);
	}
	held
}

// A paste on Windows is a group of at least this many text presses, and a
// group closes when this wait runs out with nothing read. Both come from a
// run on a Windows CI machine. A paste's console records were all waiting by
// the time its first press was read, so the wait only has to outlast a Shift
// record, which makes no event and ends a wait of zero. Keys typed 5 ms
// apart stayed one to a group.
const PASTE_KEYS: usize = 2;
const PASTE_WAIT: Duration = Duration::from_millis(2);

/// Starts the input thread, which feeds the one event channel. It stops
/// when the loop hangs up or the terminal can't be read, and it tells the
/// loop about the second. Only Windows gets the wait that turns keys into a
/// paste, because macOS and Linux have bracketed paste.
pub fn input(events: Sender<Event>) {
	// `cfg!` is an expression, so the Windows path is built and linted on
	// every system.
	let wait = cfg!(windows).then_some(PASTE_WAIT);
	thread::spawn(move || {
		let mut read = |wait: Option<Duration>| match wait {
			Some(wait) if !event::poll(wait)? => Ok(None),
			_ => event::read().map(Some),
		};
		loop {
			for event in step(&mut read, wait) {
				let last = matches!(event, Event::Hangup);
				if events.send(event).is_err() || last {
					return;
				}
			}
		}
	});
}

/// Reads one input, or one group of them, and gives the events to send on,
/// in order. `read` blocks when it gets no wait, and with a wait it gives
/// nothing once the wait runs out. Focus and mouse inputs are skipped. A
/// read error becomes `Hangup`, which is always the last event, and the
/// caller stops there.
///
/// With no `wait`, each input is one event. That is macOS and Linux, where
/// bracketed paste makes the paste event.
///
/// With a `wait`, keys that arrive back to back are a paste. That is
/// Windows, where crossterm 0.29.0 makes no paste event and a paste arrives
/// as keys. A text press opens a group. It is a press of a character, Enter,
/// or Tab, with no modifier but Shift. A press of Enter with ctrl alone is
/// one too, because Windows' console turns a pasted line feed into that key.
/// So is a press of a character with ctrl and alt both held, with or without
/// Shift, because Windows reports AltGr as the two together. `screens::typed`
/// decides that one, so a group and a text input agree on it. Each input read
/// inside the group restarts the wait, and the group closes when the wait
/// runs out with nothing read. A group of `PASTE_KEYS` text presses or more
/// goes on as one paste that holds their text, with Enter as a line break. In
/// such a paste a `q`, a leader that is a character, or a line break is text
/// and never a key. A smaller group goes on as its keys, as read, so a lone
/// text key waits out the wait first.
///
/// A press of a character with ctrl alone is a text press too, and it adds
/// nothing to the group's text. Windows' console turns a pasted control
/// character into that key, and an input drops a control character from a
/// paste. So an ETX or an ETB in a paste quits nothing and starts no leader,
/// wherever it comes in the paste. A ctrl key struck alone is a group of one,
/// so `ctrl-c` and a ctrl leader wait out the wait as a lone text key does.
///
/// Any other key press closes the group and goes on after it. A resize goes
/// on after the group too, and doesn't close it. A release never opens a
/// group and never adds text, whatever character it carries. The releases a
/// group caught go on after its paste, because `App::turn` ends a held key's
/// merge on a release.
///
/// The rule has three limits. A paste of one text press is still a key, so a
/// `q`, a line break, or a control character pasted alone acts as that key.
/// Two text keys struck within the wait of each other read as a paste, which
/// does nothing with no input open. A ctrl+Enter, a ctrl+alt chord on a
/// character, and a ctrl key on a character are text keys there, so a ctrl
/// key struck within the wait of another text key does nothing. A pasted
/// emoji is lost, because crossterm 0.29.0 makes no event for one.
///
/// A test calls this, because `input` reads the real terminal.
pub fn step(
	read: &mut impl FnMut(Option<Duration>) -> io::Result<Option<Input>>,
	wait: Option<Duration>,
) -> Vec<Event> {
	// The open group's keys and text, and what goes on after the group.
	let (mut keys, mut text, mut after) = (Vec::new(), String::new(), Vec::new());
	loop {
		let open = !keys.is_empty();
		match read(wait.filter(|_| open)) {
			Ok(Some(Input::Key(key))) => {
				let ch = wait.and_then(|_| typed(&key));
				let press = ch.is_some() || wait.is_some() && control(&key);
				if press || open && key.kind == KeyEventKind::Release {
					text.extend(ch);
					keys.push(key);
					continue;
				}
				after.push(Event::Key(key));
			}
			// A resize wakes a draw, and `App::turn` makes the next press
			// that merges wait for that draw. With `PASTE_KEYS` at 2, a
			// press read behind the resize makes the group a paste, so only
			// a paste's text and a release pass it here. Neither waits for
			// a draw, so its place among them is free, and a paste stays
			// whole.
			Ok(Some(Input::Resize(..))) => {
				after.push(Event::Resize);
				if open {
					continue;
				}
			}
			Ok(Some(Input::Paste(text))) => after.push(Event::Paste(text)),
			Ok(Some(_)) => continue,
			Ok(None) => {}
			Err(_) => after.push(Event::Hangup),
		}
		break;
	}
	// A control character counts and adds no text, so the presses are
	// counted and not the text.
	let presses = keys.iter().filter(|key| key.kind == KeyEventKind::Press);
	let paste = presses.count() >= PASTE_KEYS;
	let keys = keys
		.into_iter()
		.filter(|key| !paste || key.kind == KeyEventKind::Release);
	let paste = paste.then_some(Event::Paste(text));
	paste
		.into_iter()
		.chain(keys.map(Event::Key))
		.chain(after)
		.collect()
}

// Whether a key is a press of a character with ctrl alone, the key Windows'
// console makes of a pasted control character.
fn control(key: &KeyEvent) -> bool {
	let ctrl = key.modifiers == KeyModifiers::CONTROL;
	ctrl && key.kind == KeyEventKind::Press && matches!(key.code, KeyCode::Char(_))
}

// The character a key adds to a group, when the key is a text press.
fn typed(key: &KeyEvent) -> Option<char> {
	if key.kind != KeyEventKind::Press {
		return None;
	}
	let plain = KeyModifiers::SHIFT.contains(key.modifiers);
	match key.code {
		// A control character with no modifier types nothing in an input,
		// and it is text here all the same. An input drops it from a paste,
		// and as a key it would split the paste.
		KeyCode::Char(ch) if plain || screens::typed(*key).is_some() => Some(ch),
		// A pasted line feed.
		KeyCode::Enter if plain || key.modifiers == KeyModifiers::CONTROL => Some('\n'),
		KeyCode::Tab if plain => Some('\t'),
		_ => None,
	}
}
