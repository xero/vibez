//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	env, panic,
	process::{self, Command, Output},
	thread,
};

use vibez::term;

// The variable that tells the `child` test which part to play. The test
// runner sets it for no test, so a plain run of `child` does nothing.
const PART: &str = "VIBEZ_PANIC_PART";

// What the stand-in for ratatui's hook prints.
const STAND_IN: &str = "the stand-in hook ran";

/// Runs the `child` test alone in a process of its own, as `part`. The hook
/// is one to a process and it ends the process, so a test of it can't share
/// one with the tests around it. The child's test runner keeps its hands off
/// stderr, so what the hook prints there comes back as written.
fn play(part: &str) -> Output {
	Command::new(env::current_exe().unwrap())
		.args(["--exact", "child", "--nocapture", "--test-threads=1"])
		.env(PART, part)
		.output()
		.unwrap()
}

fn stderr(out: &Output) -> String {
	String::from_utf8_lossy(&out.stderr).into_owned()
}

// What a panic says when a guard catches it, and when none does.
const QUIET: &str = "caught, so never printed";
const LOUD: &str = "not caught";

// What a drop says when it panics while a caught panic unwinds.
const DROP: &str = "a drop panicked during the unwind";

// What the `signals` part prints once it takes the signals, and once the
// quit event of the first one comes.
#[cfg(unix)]
const READY: &str = "ready for a signal";
#[cfg(unix)]
const HEARD: &str = "the quit event came";

/// A value whose drop panics.
struct Bomb;

impl Drop for Bomb {
	fn drop(&mut self) {
		panic!("{DROP}")
	}
}

/// A guarded read that panics.
fn caught() -> Option<u8> {
	term::guard(|| panic!("{QUIET}"))
}

/// Runs `first` and then panics with no guard, on a thread of its own. The
/// hook ends the process there. A process that lives on exits with status 3
/// instead. The test runner exits with 101 too, but only for a test that
/// failed, and this one then never does.
fn die(first: fn()) -> ! {
	let both = move || {
		first();
		panic!("{LOUD}")
	};
	let _ = thread::spawn(both).join();
	process::exit(3)
}

#[test]
fn child() {
	let Ok(part) = env::var(PART) else { return };
	term::hook();
	match part.as_str() {
		// The guard on this thread and on one more. Each thread carries on
		// with the caller's fallback, and the answer of a read that didn't
		// panic comes back whole.
		"contained" => {
			let read = || (caught().unwrap_or(7), term::guard(|| 9));
			assert_eq!(read(), (7, Some(9)));
			assert_eq!(thread::spawn(read).join().unwrap(), (7, Some(9)));
		}
		"fatal" => die(|| ()),
		// The mark is lifted once the guarded read ends, so the same
		// thread's next panic is not taken for a caught one.
		"fatal after caught" => die(|| assert_eq!(caught(), None)),
		// A hook put on top of vibez's, the way ratatui's init adds one
		// that restores and then calls the hook under it. A later call of
		// `hook` drops it, so it never runs. The stand-in prints where
		// such a hook would restore.
		"rehook" => {
			let under = panic::take_hook();
			panic::set_hook(Box::new(move |info| {
				eprintln!("{STAND_IN}");
				under(info);
			}));
			term::hook();
			die(|| assert_eq!(caught(), None))
		}
		// A guarded read that panics while it holds a value whose drop
		// panics too. The second panic comes during the unwind of the
		// first, so the guard can't catch it and the hook ends the process.
		"double" => {
			let _: Option<()> = term::guard(|| {
				let _bomb = Bomb;
				panic!("{QUIET}")
			});
		}
		// Takes the two signals and reads the quit event of the first. It
		// then stops reading for 5 s and keeps the channel open, so nothing
		// acts on a second signal but the signal thread. A child that
		// outlives the 5 s exits with status 0.
		#[cfg(unix)]
		"signals" => {
			let (tx, rx) = std::sync::mpsc::channel();
			term::signals(tx);
			println!("{READY}");
			if matches!(rx.recv(), Ok(vibez::app::Event::Quit)) {
				println!("{HEARD}");
			}
			thread::sleep(std::time::Duration::from_secs(5));
		}
		part => panic!("no part named {part}"),
	}
}

#[test]
fn contained() {
	let out = play("contained");
	assert_eq!(out.status.code(), Some(0));
	assert_eq!(stderr(&out), "");
}

#[test]
fn fatal() {
	for part in ["fatal", "fatal after caught"] {
		let out = play(part);
		let stderr = stderr(&out);
		assert_eq!(out.status.code(), Some(101), "{part}: {stderr}");
		assert!(stderr.contains(LOUD), "{part}: {stderr}");
		assert!(!stderr.contains(QUIET), "{part}: {stderr}");
	}
}

#[test]
fn rehook() {
	let out = play("rehook");
	let stderr = stderr(&out);
	assert_eq!(out.status.code(), Some(101), "{stderr}");
	assert!(stderr.contains(LOUD), "{stderr}");
	assert!(
		!stderr.contains(QUIET) && !stderr.contains(STAND_IN),
		"{stderr}"
	);
}

#[test]
fn double() {
	let out = play("double");
	let stderr = stderr(&out);
	assert_eq!(out.status.code(), Some(101), "{stderr}");
	assert!(stderr.contains(DROP), "{stderr}");
}

/// The second SIGTERM and the second SIGINT each end a vibez that no longer
/// reads its events, and the first one only asks it to quit. The parent
/// sends the second signal once the child has read the quit event of the
/// first, so the two can't arrive as one.
#[cfg(unix)]
#[test]
fn second_signal() {
	use std::{
		io::{BufRead, BufReader},
		os::unix::process::ExitStatusExt,
		process::Stdio,
	};
	// POSIX.1-2017 kill, OPTIONS, fixes the number of each of the two.
	for (name, number) in [("TERM", 15), ("INT", 2)] {
		let mut child = Command::new(env::current_exe().unwrap())
			.args(["--exact", "child", "--nocapture", "--test-threads=1"])
			.env(PART, "signals")
			.stdout(Stdio::piped())
			.spawn()
			.unwrap();
		let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
		let mut said = |text| lines.by_ref().any(|line| line.unwrap().ends_with(text));
		let pid = child.id().to_string();
		let kill = || {
			Command::new("kill")
				.args(["-s", name, &pid])
				.status()
				.unwrap()
		};
		assert!(said(READY), "{name}");
		assert!(kill().success(), "{name}");
		assert!(said(HEARD), "{name}");
		assert!(kill().success(), "{name}");
		assert_eq!(child.wait().unwrap().signal(), Some(number), "{name}");
	}
}
