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
		// ratatui's init takes the current hook and sets one that restores
		// the terminal and then calls the taken hook. The stand-in is put
		// on the same way, and it prints where ratatui's restores. The
		// second call of `hook` is the step `term::init` runs after that
		// init.
		"rehook" => {
			let under = panic::take_hook();
			panic::set_hook(Box::new(move |info| {
				eprintln!("{STAND_IN}");
				under(info);
			}));
			term::hook();
			die(|| assert_eq!(caught(), None))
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
