//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{collections::VecDeque, io, time::Duration};

use crossterm::event::{
	Event as Input, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind,
};
use vibez::{app::Event, term};

// The wait the tests hand the step. The step takes any wait, and each time in
// a script is set against this one.
const WAIT: Duration = Duration::from_millis(10);

/// One line of a script: the time the terminal has it to read, in
/// milliseconds on the script's own clock, and the input or the read error.
type Line = (u64, io::Result<Input>);

/// A terminal that plays a script back. No test sleeps, because a read that
/// waits moves the script's clock and no other.
struct Script {
	now: u64,
	lines: VecDeque<Line>,
	// The wait of each read, in the order the step asked.
	asked: Vec<Option<Duration>>,
}

impl Script {
	fn read(&mut self, wait: Option<Duration>) -> io::Result<Option<Input>> {
		self.asked.push(wait);
		let end = wait.map(|wait| self.now + wait.as_millis() as u64);
		let at = self.lines.front().map(|line| line.0);
		match (at, end) {
			// The real read would block for good.
			(None, None) => panic!("a read with no wait, past the end of the script"),
			(at, Some(end)) if at.is_none_or(|at| at >= end) => {
				self.now = end;
				Ok(None)
			}
			_ => {
				let (at, input) = self.lines.pop_front().unwrap();
				self.now = self.now.max(at);
				input.map(Some)
			}
		}
	}
}

/// Steps through `lines` until they are read out. It gives the events of each
/// step, and the wait of each read.
fn play<const N: usize>(
	lines: [Line; N],
	wait: Option<Duration>,
) -> (Vec<Vec<Event>>, Vec<Option<Duration>>) {
	let mut script = Script {
		now: 0,
		lines: lines.into(),
		asked: Vec::new(),
	};
	let mut steps = Vec::new();
	while !script.lines.is_empty() {
		steps.push(term::step(&mut |wait| script.read(wait), wait));
	}
	(steps, script.asked)
}

/// Checks the events of each step. `Event` holds the player's types and has
/// no equality, so the two sides are compared as they print.
#[track_caller]
fn same<const N: usize>(got: &[Vec<Event>], want: [&[Event]; N]) {
	assert_eq!(format!("{got:#?}"), format!("{want:#?}"));
}

fn key(code: KeyCode, mods: KeyModifiers, kind: KeyEventKind) -> KeyEvent {
	KeyEvent::new_with_kind(code, mods, kind)
}

// A press of a key with no modifier.
fn down(code: KeyCode) -> KeyEvent {
	key(code, KeyModifiers::NONE, KeyEventKind::Press)
}

// A release of a key with no modifier.
fn up(code: KeyCode) -> KeyEvent {
	key(code, KeyModifiers::NONE, KeyEventKind::Release)
}

fn ch(ch: char) -> KeyCode {
	KeyCode::Char(ch)
}

// A script's line for a key.
fn line(at: u64, key: KeyEvent) -> Line {
	(at, Ok(Input::Key(key)))
}

fn mouse() -> Input {
	Input::Mouse(MouseEvent {
		kind: MouseEventKind::Moved,
		column: 0,
		row: 0,
		modifiers: KeyModifiers::NONE,
	})
}

#[test]
fn paste_group() {
	// Two text presses within the wait of each other are a paste, the
	// smallest one. The first read blocks, and each read after it waits.
	let (steps, asked) = play([line(0, down(ch('a'))), line(1, down(ch('b')))], Some(WAIT));
	same(&steps, [&[Event::Paste("ab".into())]]);
	assert_eq!(asked, [None, Some(WAIT), Some(WAIT)]);

	// A paste as Windows sends it, a press and a release for each character.
	// Each event comes 6 ms after the one before, so the whole paste takes
	// far longer than one wait, and the wait starts again at each event. A
	// capital comes with Shift, a line break is Enter, and a tab is Tab. The
	// releases the group caught follow the paste.
	let shift = |kind| key(ch('W'), KeyModifiers::SHIFT, kind);
	let keys = [
		down(ch('q')),
		up(ch('q')),
		down(ch(' ')),
		up(ch(' ')),
		shift(KeyEventKind::Press),
		shift(KeyEventKind::Release),
		down(KeyCode::Enter),
		up(KeyCode::Enter),
		down(KeyCode::Tab),
		up(KeyCode::Tab),
		down(ch('é')),
		up(ch('é')),
	];
	let mut at = 0;
	let lines = keys.map(|key| {
		at += 6;
		line(at, key)
	});
	let (steps, _) = play(lines, Some(WAIT));
	let releases = keys
		.into_iter()
		.filter(|key| key.kind == KeyEventKind::Release);
	let mut want = vec![Event::Paste("q W\n\té".into())];
	want.extend(releases.map(Event::Key));
	same(&steps, [&want]);
}

#[test]
fn lone_key() {
	let j = ch('j');

	// Two taps of one key. The first tap's release comes within the wait of
	// its press, so the group catches it, and the wait then runs out before
	// the second press. Each tap goes on as its press and then its release.
	let taps = [
		line(0, down(j)),
		line(3, up(j)),
		line(20, down(j)),
		line(23, up(j)),
	];
	let (steps, _) = play(taps, Some(WAIT));
	let tap = [Event::Key(down(j)), Event::Key(up(j))];
	same(&steps, [&tap, &tap]);

	// A release that comes after the wait ran out goes on alone, and so does
	// a lone Enter or Tab, which stays a key.
	let slow = [
		line(0, down(j)),
		line(50, up(j)),
		line(100, down(KeyCode::Enter)),
		line(150, down(KeyCode::Tab)),
	];
	let (steps, _) = play(slow, Some(WAIT));
	same(
		&steps,
		[
			&[Event::Key(down(j))],
			&[Event::Key(up(j))],
			&[Event::Key(down(KeyCode::Enter))],
			&[Event::Key(down(KeyCode::Tab))],
		],
	);
}

#[test]
fn group_ends() {
	let press = |code, mods| key(code, mods, KeyEventKind::Press);
	for end in [
		down(KeyCode::Left),
		down(KeyCode::Esc),
		down(KeyCode::Backspace),
		press(KeyCode::Left, KeyModifiers::CONTROL),
		press(ch('x'), KeyModifiers::ALT),
	] {
		// The key lands in the middle of four text presses, all within the
		// wait. The two before it are one paste, the key follows them, and
		// the two after it are the next paste.
		let lines = [
			line(0, down(ch('a'))),
			line(1, down(ch('b'))),
			line(2, end),
			line(3, down(ch('c'))),
			line(4, down(ch('d'))),
		];
		let (steps, _) = play(lines, Some(WAIT));
		same(
			&steps,
			[
				&[Event::Paste("ab".into()), Event::Key(end)],
				&[Event::Paste("cd".into())],
			],
		);

		// A group short of a paste goes first too, as its press and the
		// release it caught. The key opens no group of its own, so the `q`
		// after it is a lone key.
		let lines = [
			line(0, down(ch('a'))),
			line(1, up(ch('a'))),
			line(2, end),
			line(3, down(ch('q'))),
		];
		let (steps, _) = play(lines, Some(WAIT));
		same(
			&steps,
			[
				&[
					Event::Key(down(ch('a'))),
					Event::Key(up(ch('a'))),
					Event::Key(end),
				],
				&[Event::Key(down(ch('q')))],
			],
		);
	}
}

#[test]
fn group_others() {
	// A resize, two focus changes, and a mouse move inside a paste. None of
	// them splits it. The resize goes on after the group, and the rest go
	// nowhere.
	let lines = [
		line(0, down(ch('a'))),
		(1, Ok(Input::Resize(80, 24))),
		(2, Ok(Input::FocusLost)),
		line(3, down(ch('b'))),
		(4, Ok(mouse())),
		(5, Ok(Input::FocusGained)),
		line(6, up(ch('b'))),
	];
	let (steps, _) = play(lines, Some(WAIT));
	same(
		&steps,
		[&[
			Event::Paste("ab".into()),
			Event::Key(up(ch('b'))),
			Event::Resize,
		]],
	);

	// The same holds in a group short of a paste.
	let lines = [
		line(0, down(ch('a'))),
		(1, Ok(Input::Resize(80, 24))),
		(2, Ok(Input::FocusLost)),
		line(3, up(ch('a'))),
	];
	let (steps, _) = play(lines, Some(WAIT));
	same(
		&steps,
		[&[
			Event::Key(down(ch('a'))),
			Event::Key(up(ch('a'))),
			Event::Resize,
		]],
	);

	// A read error inside a group. The group goes first, as a paste or as
	// its key, and the step's last event is the hangup that stops the
	// caller.
	let gone = || Err(io::Error::other("the terminal is gone"));
	let lines = [line(0, down(ch('a'))), line(1, down(ch('b'))), (2, gone())];
	let (steps, _) = play(lines, Some(WAIT));
	same(&steps, [&[Event::Paste("ab".into()), Event::Hangup]]);
	let (steps, _) = play([line(0, down(ch('a'))), (1, gone())], Some(WAIT));
	same(&steps, [&[Event::Key(down(ch('a'))), Event::Hangup]]);
}

#[test]
fn release_only() {
	// Releases that carry a character with no press before them, the form
	// crossterm 0.29.0 gives an Alt code. Each goes on as a release, alone.
	// Neither opens a group, so no read waits.
	let lines = [line(0, up(ch('é'))), line(1, up(ch('ñ')))];
	let (steps, asked) = play(lines, Some(WAIT));
	same(
		&steps,
		[&[Event::Key(up(ch('é')))], &[Event::Key(up(ch('ñ')))]],
	);
	assert_eq!(asked, [None, None]);

	// Inside a group such a release adds no text. One press and two
	// releases are a lone key, with the releases after it.
	let lines = [
		line(0, down(ch('a'))),
		line(1, up(ch('é'))),
		line(2, up(ch('a'))),
	];
	let (steps, _) = play(lines, Some(WAIT));
	same(
		&steps,
		[&[
			Event::Key(down(ch('a'))),
			Event::Key(up(ch('é'))),
			Event::Key(up(ch('a'))),
		]],
	);

	// A paste's text holds its presses only. The releases follow it, and
	// that goes for a release of Enter as well.
	let lines = [
		line(0, down(ch('a'))),
		line(1, up(ch('é'))),
		line(2, down(ch('b'))),
		line(3, up(KeyCode::Enter)),
	];
	let (steps, _) = play(lines, Some(WAIT));
	same(
		&steps,
		[&[
			Event::Paste("ab".into()),
			Event::Key(up(ch('é'))),
			Event::Key(up(KeyCode::Enter)),
		]],
	);
}

#[test]
fn no_wait() {
	// Every kind of input, a millisecond apart, with the wait off. Each one
	// maps as the input thread always mapped it: a key, a paste, and a
	// resize to one event each, in order, a focus change and a mouse move
	// to none, and a read error to the hangup. Keys this close together
	// stay keys, and no read waits.
	let ctrl = key(ch('c'), KeyModifiers::CONTROL, KeyEventKind::Press);
	let inputs = [
		Ok(Input::Key(down(ch('a')))),
		Ok(Input::Key(down(ch('b')))),
		Ok(Input::Key(up(ch('b')))),
		Ok(Input::Key(down(KeyCode::Enter))),
		Ok(Input::FocusGained),
		Ok(Input::Key(down(KeyCode::Left))),
		Ok(Input::Paste("x\ny".into())),
		Ok(mouse()),
		Ok(Input::Resize(80, 24)),
		Ok(Input::FocusLost),
		Ok(Input::Key(ctrl)),
		Err(io::Error::other("the terminal is gone")),
	];
	let mut at = 0;
	let lines = inputs.map(|input| {
		at += 1;
		(at, input)
	});
	let (steps, asked) = play(lines, None);
	same(
		&steps,
		[
			&[Event::Key(down(ch('a')))],
			&[Event::Key(down(ch('b')))],
			&[Event::Key(up(ch('b')))],
			&[Event::Key(down(KeyCode::Enter))],
			&[Event::Key(down(KeyCode::Left))],
			&[Event::Paste("x\ny".into())],
			&[Event::Resize],
			&[Event::Key(ctrl)],
			&[Event::Hangup],
		],
	);
	assert_eq!(asked, [None; 12]);
}

#[test]
fn ctrl_enter() {
	// Windows' console turns a pasted line feed into a press of Enter with
	// ctrl held.
	let feed = |kind| key(KeyCode::Enter, KeyModifiers::CONTROL, kind);
	let (press, release) = (feed(KeyEventKind::Press), feed(KeyEventKind::Release));

	// `ab`, a line break, and `cd`, from a terminal that hands the console a
	// carriage return and a line feed for the break. They come as Enter and
	// then ctrl+Enter, and both are line breaks in one paste.
	let keys = [
		down(ch('a')),
		up(ch('a')),
		down(ch('b')),
		up(ch('b')),
		down(KeyCode::Enter),
		up(KeyCode::Enter),
		press,
		release,
		down(ch('c')),
		up(ch('c')),
		down(ch('d')),
		up(ch('d')),
	];
	let mut at = 0;
	let lines = keys.map(|key| {
		at += 1;
		line(at, key)
	});
	let (steps, _) = play(lines, Some(WAIT));
	let releases = keys
		.into_iter()
		.filter(|key| key.kind == KeyEventKind::Release);
	let mut want = vec![Event::Paste("ab\n\ncd".into())];
	want.extend(releases.map(Event::Key));
	same(&steps, [&want]);

	// A break that is a line feed alone, at the start, in the middle, and at
	// the end of a paste. The first one opens the group.
	let lines = [
		line(0, press),
		line(1, down(ch('a'))),
		line(2, press),
		line(3, down(ch('b'))),
		line(4, press),
	];
	let (steps, _) = play(lines, Some(WAIT));
	same(&steps, [&[Event::Paste("\na\nb\n".into())]]);

	// A lone ctrl+Enter is a group of one, so it goes on as the key it was,
	// ctrl and all, with the release it caught.
	let lines = [line(0, press), line(3, release), line(50, down(ch('q')))];
	let (steps, _) = play(lines, Some(WAIT));
	same(
		&steps,
		[
			&[Event::Key(press), Event::Key(release)],
			&[Event::Key(down(ch('q')))],
		],
	);

	// With the wait off it is a key like any other.
	let (steps, asked) = play([line(0, down(ch('a'))), line(1, press)], None);
	same(&steps, [&[Event::Key(down(ch('a')))], &[Event::Key(press)]]);
	assert_eq!(asked, [None, None]);
}
#[test]
fn altgr() {
	// Windows reports a character typed with AltGr as one typed with ctrl
	// and alt both held, and its console gives a pasted one the same two.
	let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
	let at = |kind| key(ch('@'), altgr, kind);
	let (press, release) = (at(KeyEventKind::Press), at(KeyEventKind::Release));

	// `n@home` on a layout that types `@` with AltGr is one paste.
	let keys = [
		down(ch('n')),
		up(ch('n')),
		press,
		release,
		down(ch('h')),
		up(ch('h')),
		down(ch('o')),
		up(ch('o')),
		down(ch('m')),
		up(ch('m')),
		down(ch('e')),
		up(ch('e')),
	];
	let mut at = 0;
	let lines = keys.map(|key| {
		at += 1;
		line(at, key)
	});
	let (steps, _) = play(lines, Some(WAIT));
	let releases = keys
		.into_iter()
		.filter(|key| key.kind == KeyEventKind::Release);
	let mut want = vec![Event::Paste("n@home".into())];
	want.extend(releases.map(Event::Key));
	same(&steps, [&want]);

	// Such a character opens a group too, and Shift held with the two
	// changes nothing.
	let shift = key(ch('É'), altgr | KeyModifiers::SHIFT, KeyEventKind::Press);
	let (steps, _) = play([line(0, press), line(1, shift)], Some(WAIT));
	same(&steps, [&[Event::Paste("@É".into())]]);

	// A lone one is a group of one, so it goes on as the key it was, ctrl
	// and alt and all, with the release it caught.
	let lines = [line(0, press), line(3, release), line(50, down(ch('q')))];
	let (steps, _) = play(lines, Some(WAIT));
	same(
		&steps,
		[
			&[Event::Key(press), Event::Key(release)],
			&[Event::Key(down(ch('q')))],
		],
	);

	// A control character with no modifier types nothing in an input, and
	// it is a text press all the same. As a key it would split the paste,
	// and as text the input drops it from the paste.
	let lines = [
		line(0, down(ch('a'))),
		line(1, down(ch('\u{85}'))),
		line(2, down(ch('b'))),
	];
	let (steps, _) = play(lines, Some(WAIT));
	same(&steps, [&[Event::Paste("a\u{85}b".into())]]);
}

#[test]
fn paste_ctrl() {
	use KeyEventKind::{Press, Release};
	use ratatui::{Terminal, backend::TestBackend};
	use std::time::Instant;
	use vibez::{app::App, config::Settings, shell};

	// Windows' console turns a pasted control character into a press of its
	// letter with ctrl held. A Windows CI machine sent a pasted `a`, ETX,
	// `b` and a pasted `a`, ETB, `b` as these keys, with `c` and `w`.
	let ctrl = |c, kind| key(ch(c), KeyModifiers::CONTROL, kind);
	// The keys of a paste, a millisecond apart.
	fn sent<const N: usize>(keys: [KeyEvent; N]) -> [Line; N] {
		let mut at = 0;
		keys.map(|key| {
			at += 1;
			line(at, key)
		})
	}
	let burst = |c| {
		sent([
			down(ch('a')),
			up(ch('a')),
			ctrl(c, Press),
			ctrl(c, Release),
			down(ch('b')),
			up(ch('b')),
		])
	};
	// The press is text that adds nothing, since an input drops a control
	// character from a paste. So the paste stays whole, and the releases
	// follow it.
	for c in ['c', 'w'] {
		let (steps, _) = play(burst(c), Some(WAIT));
		let paste = [
			Event::Paste("ab".into()),
			Event::Key(up(ch('a'))),
			Event::Key(ctrl(c, Release)),
			Event::Key(up(ch('b'))),
		];
		same(&steps, [&paste]);
	}

	// One that leads a paste opens the group, as a pasted ETX and `abc`
	// does.
	let lead = |c| {
		sent([
			ctrl(c, Press),
			ctrl(c, Release),
			down(ch('a')),
			up(ch('a')),
			down(ch('b')),
			up(ch('b')),
			down(ch('c')),
			up(ch('c')),
		])
	};
	// One that follows a single text press counts as the group's second, as
	// a pasted `a` and ETX does. So that group is a paste too, of the `a`
	// alone.
	let trail = |c| sent([down(ch('a')), up(ch('a')), ctrl(c, Press), ctrl(c, Release)]);
	for c in ['c', 'w'] {
		let (steps, _) = play(lead(c), Some(WAIT));
		let paste = [
			Event::Paste("abc".into()),
			Event::Key(ctrl(c, Release)),
			Event::Key(up(ch('a'))),
			Event::Key(up(ch('b'))),
			Event::Key(up(ch('c'))),
		];
		same(&steps, [&paste]);
		let (steps, _) = play(trail(c), Some(WAIT));
		let paste = [
			Event::Paste("a".into()),
			Event::Key(up(ch('a'))),
			Event::Key(ctrl(c, Release)),
		];
		same(&steps, [&paste]);
	}

	// A lone one is a group of one, so it is still its key, with the release
	// it caught. Like a lone text key, it waits out the wait first.
	let lone = || [line(0, ctrl('c', Press)), line(3, ctrl('c', Release))];
	let (steps, asked) = play(lone(), Some(WAIT));
	same(
		&steps,
		[&[Event::Key(ctrl('c', Press)), Event::Key(ctrl('c', Release))]],
	);
	assert_eq!(asked, [None, Some(WAIT), Some(WAIT)]);
	// With the wait off it opens no group, and no read waits.
	let (steps, asked) = play(lone(), None);
	same(
		&steps,
		[
			&[Event::Key(ctrl('c', Press))],
			&[Event::Key(ctrl('c', Release))],
		],
	);
	assert_eq!(asked, [None, None]);

	// What the loop makes of each. The leader and `n`, twice, reach the
	// playlist browser, where `n` opens a name.
	let now = Instant::now();
	let named = || {
		let mut app = App::new(Settings::default());
		for c in ['w', 'n', 'w', 'n', 'n'] {
			let held = if c == 'w' {
				KeyModifiers::CONTROL
			} else {
				KeyModifiers::NONE
			};
			app.update(Event::Key(key(ch(c), held, Press)), now);
		}
		app
	};
	for c in ['c', 'w'] {
		let pastes = [
			(play(burst(c), Some(WAIT)).0, "name: abn▏"),
			(play(lead(c), Some(WAIT)).0, "name: abcn▏"),
			(play(trail(c), Some(WAIT)).0, "name: an▏"),
		];
		for (steps, name) in pastes {
			let mut app = named();
			for event in steps.into_iter().flatten() {
				app.update(event, now);
			}
			// The paste quit nothing and started no leader, so this `n` is
			// typed after it.
			app.update(Event::Key(down(ch('n'))), now);
			assert!(!app.quit(), "{c} {name}");
			let mut term = Terminal::new(TestBackend::new(31, 9)).unwrap();
			term.draw(|frame| shell::draw(&mut app.shell, &app.shared, &app.settings, frame, now))
				.unwrap();
			let buf = term.backend().buffer();
			let header: String = (0..31).map(|x| buf[(x, 1)].symbol()).collect();
			assert!(header.contains(name), "{c}: {header}");
		}
	}
	// The lone ctrl+`c` still quits.
	let mut app = named();
	for event in play(lone(), Some(WAIT)).0.into_iter().flatten() {
		app.update(event, now);
	}
	assert!(app.quit());
}
