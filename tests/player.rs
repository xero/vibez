//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

mod common;

use std::{
	fs,
	path::PathBuf,
	sync::mpsc::{self, Receiver, Sender},
	time::{Duration, Instant},
};

use vibez::player::{self, Command, Event, Output, State};
use vibez::player::{Fault, Rig};

// The plan's steps: a seek jumps 5 seconds, and a volume key moves 5 percent.
const SEEK: Duration = Duration::from_secs(5);
const VOLUME: f32 = 0.05;

/// How long a paused or stopped player must stay quiet.
const QUIET: Duration = Duration::from_millis(600);

/// A player with no sound device, the sender of its commands, and its events.
fn silent() -> (Sender<Command>, Receiver<Event>) {
	let (tx, rx) = mpsc::channel();
	let commands = player::spawn(Output::Silent, move |event| {
		let _ = tx.send(event);
	});
	(commands, rx)
}

/// A player on a rigged output, with the rig's switches.
fn rigged() -> (Rig, Sender<Command>, Receiver<Event>) {
	let (tx, rx) = mpsc::channel();
	let rig = Rig::default();
	let commands = player::spawn(Output::Rigged(rig.clone()), move |event| {
		let _ = tx.send(event);
	});
	(rig, commands, rx)
}

/// Writes `ms` of silence as a WAV file: 16-bit PCM, mono, 8000 Hz.
fn wav(file: PathBuf, ms: u32) -> PathBuf {
	const RATE: u32 = 8000;
	let data = vec![0; (RATE * 2 / 1000 * ms) as usize];
	let size = data.len() as u32;
	let bytes = [
		b"RIFF",
		&(36 + size).to_le_bytes()[..],
		b"WAVEfmt ",
		// The format chunk's size, then PCM, and one channel.
		&16u32.to_le_bytes(),
		&1u16.to_le_bytes(),
		&1u16.to_le_bytes(),
		&RATE.to_le_bytes(),
		// Bytes a second, bytes a sample, and bits a sample.
		&(RATE * 2).to_le_bytes(),
		&2u16.to_le_bytes(),
		&16u16.to_le_bytes(),
		b"data",
		&size.to_le_bytes(),
		&data,
	]
	.concat();
	fs::write(&file, bytes).unwrap();
	file
}

/// Writes `ms` of a 440 Hz sine as a WAV file: 16-bit PCM, stereo, 44100 Hz.
/// The right channel is the left one turned over, so the two samples of a
/// frame show which is which.
fn sine(file: PathBuf, ms: u32) -> PathBuf {
	const RATE: u32 = 44_100;
	let data: Vec<u8> = (0..RATE / 1000 * ms)
		.flat_map(|i| {
			let turn = f64::from(i) * 440.0 / f64::from(RATE);
			let left = ((turn * std::f64::consts::TAU).sin() * 8192.0) as i16;
			[left, -left]
		})
		.flat_map(i16::to_le_bytes)
		.collect();
	let size = data.len() as u32;
	let bytes = [
		b"RIFF",
		&(36 + size).to_le_bytes()[..],
		b"WAVEfmt ",
		// The format chunk's size, then PCM, and two channels.
		&16u32.to_le_bytes(),
		&1u16.to_le_bytes(),
		&2u16.to_le_bytes(),
		&RATE.to_le_bytes(),
		// Bytes a second, bytes a frame, and bits a sample.
		&(RATE * 4).to_le_bytes(),
		&4u16.to_le_bytes(),
		&16u16.to_le_bytes(),
		b"data",
		&size.to_le_bytes(),
		&data,
	]
	.concat();
	fs::write(&file, bytes).unwrap();
	file
}

/// The samples of a sample event.
fn samples(event: &Event) -> Option<&[f32]> {
	match event {
		Event::Samples { samples, .. } => Some(samples),
		_ => None,
	}
}

/// No sample event arrives for `QUIET`.
fn deaf(events: &Receiver<Event>) {
	let end = Instant::now() + QUIET;
	while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
		assert!(samples(&event).is_none(), "samples nobody listens to");
	}
}

/// The next event, whatever it is.
fn next(events: &Receiver<Event>) -> Event {
	events
		.recv_timeout(Duration::from_secs(5))
		.expect("no event in 5 seconds")
}

/// The next event that `pick` takes. The ones before it are dropped.
fn wait<T>(events: &Receiver<Event>, pick: impl Fn(&Event) -> Option<T>) -> T {
	loop {
		if let Some(found) = pick(&next(events)) {
			return found;
		}
	}
}

fn position(event: &Event) -> Option<Duration> {
	match event {
		Event::Position(at) => Some(*at),
		_ => None,
	}
}

/// No position event arrives for `QUIET`.
fn quiet(events: &Receiver<Event>) {
	let end = Instant::now() + QUIET;
	while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
		assert!(position(&event).is_none(), "{event:?} from an idle player");
	}
}

fn near(a: Duration, b: Duration) -> bool {
	a.abs_diff(b) < Duration::from_millis(100)
}

/// How many position events a wait reads before it fails. They come while a
/// track plays whatever else happens, so a wait that counted none of them
/// could hang the test.
const PATIENCE: usize = 40;

/// The first position past `from`. Any other event fails the test.
fn past(events: &Receiver<Event>, from: Duration) -> Duration {
	(0..PATIENCE)
		.find_map(|_| match next(events) {
			Event::Position(at) => (at > from).then_some(at),
			other => panic!("{other:?}"),
		})
		.expect("the position stands still")
}

#[test]
fn controls() {
	let dir = common::tmp("controls");
	// Each file is longer than two seek steps.
	let queue: Vec<_> = ["a.wav", "b.wav", "c.wav"]
		.map(|name| wav(dir.join(name), 12_000))
		.into();
	let (player, events) = silent();
	let send = |command| player.send(command).unwrap();
	assert_eq!(next(&events), Event::Volume(1.0));
	send(Command::Load(queue));
	assert_eq!(next(&events), Event::Track(0));

	// Play, and the position moves.
	send(Command::Play);
	assert_eq!(next(&events), Event::State(State::Playing));
	assert_eq!(next(&events), Event::Position(Duration::ZERO));
	assert!(wait(&events, position) > Duration::ZERO);

	// Pause holds the position and sends no more of them.
	send(Command::Pause);
	wait(&events, |e| {
		(*e == Event::State(State::Paused)).then_some(())
	});
	let paused = wait(&events, position);
	assert!(paused > Duration::ZERO);
	quiet(&events);

	// The seeks run while paused, so the position moves by nothing but the
	// step. The first one also shows that the pause held the position.
	send(Command::Forward);
	let once = wait(&events, position);
	assert!(near(once, paused + SEEK), "{paused:?} to {once:?}");
	send(Command::Forward);
	let twice = wait(&events, position);
	assert!(near(twice, once + SEEK), "{once:?} to {twice:?}");
	send(Command::Rewind);
	let back = wait(&events, position);
	assert!(near(back, twice - SEEK), "{twice:?} to {back:?}");
	send(Command::Rewind);
	assert!(near(wait(&events, position), paused));
	// Less than a step is left, so this one stops at zero.
	send(Command::Rewind);
	assert_eq!(next(&events), Event::Position(Duration::ZERO));

	// Play again, then stop, which goes back to the start.
	send(Command::Play);
	assert_eq!(next(&events), Event::State(State::Playing));
	assert!(wait(&events, position) > Duration::ZERO);
	send(Command::Stop);
	wait(&events, |e| {
		(*e == Event::State(State::Stopped)).then_some(())
	});
	assert_eq!(next(&events), Event::Position(Duration::ZERO));
	quiet(&events);

	// The volume moves by the step and stays between 0 and 1.
	let volume = |command| {
		send(command);
		match next(&events) {
			Event::Volume(volume) => volume,
			other => panic!("{other:?}"),
		}
	};
	assert!((volume(Command::VolumeDown) - (1.0 - VOLUME)).abs() < 1e-6);
	assert_eq!(volume(Command::VolumeUp), 1.0);
	assert_eq!(volume(Command::VolumeUp), 1.0);
	for step in 1..=20 {
		let want = 1.0 - VOLUME * step as f32;
		assert!((volume(Command::VolumeDown) - want).abs() < 1e-6);
	}
	assert_eq!(volume(Command::VolumeDown), 0.0);

	// Next and previous walk the queue. At an end they send nothing, so
	// the next event belongs to the command after.
	send(Command::Next);
	assert_eq!(next(&events), Event::Track(1));
	send(Command::Next);
	assert_eq!(next(&events), Event::Track(2));
	send(Command::Next);
	send(Command::Previous);
	assert_eq!(next(&events), Event::Track(1));
	send(Command::Previous);
	assert_eq!(next(&events), Event::Track(0));
	send(Command::Previous);
	assert!((volume(Command::VolumeUp) - VOLUME).abs() < 1e-6);

	// A stopped player stays stopped on the new track, and a playing one
	// plays it.
	send(Command::Play);
	assert_eq!(next(&events), Event::State(State::Playing));
	send(Command::Next);
	wait(&events, |e| (*e == Event::Track(1)).then_some(()));
	assert_eq!(next(&events), Event::State(State::Playing));
	assert_eq!(next(&events), Event::Position(Duration::ZERO));
	assert!(wait(&events, position) > Duration::ZERO);

	// A file that won't decode is skipped the way the player was going, and
	// a skip that runs off an end of the queue stops the player.
	let queue = ["bad.m4a", "a.wav", "bad.m4a", "c.wav", "bad.m4a"].map(|name| dir.join(name));
	fs::write(&queue[0], "not audio").unwrap();
	send(Command::Load(queue.into()));
	let track = |at| wait(&events, |e| (*e == Event::Track(at)).then_some(()));
	// What comes after the place a command names: the place the skip lands
	// on when there is one, the state, the track's start, and the error.
	let skipped = |to: Option<usize>, state| {
		if let Some(to) = to {
			assert_eq!(next(&events), Event::Track(to));
		}
		assert_eq!(next(&events), Event::State(state));
		assert_eq!(next(&events), Event::Position(Duration::ZERO));
		assert!(matches!(next(&events), Event::Error(e) if e.ends_with(": bad.m4a")));
	};
	track(0);
	for _ in 0..3 {
		send(Command::Next);
	}
	track(3);
	send(Command::Play);
	assert_eq!(next(&events), Event::State(State::Playing));
	// Previous crosses the bad file to the track before it, and then runs
	// off the start.
	send(Command::Previous);
	track(2);
	skipped(Some(1), State::Playing);
	send(Command::Previous);
	track(0);
	skipped(None, State::Stopped);
	// Play and next cross a bad file forward, and next runs off the end.
	send(Command::Play);
	skipped(Some(1), State::Playing);
	send(Command::Next);
	track(2);
	skipped(Some(3), State::Playing);
	send(Command::Next);
	track(4);
	skipped(None, State::Stopped);
}

#[test]
fn track_end() {
	let dir = common::tmp("track_end");
	let tagged = dir.join("tagged.mp3");
	common::tagged(&tagged, "converge", "jane doe", "the album", b"picture");
	let short = wav(dir.join("short.wav"), 300);
	let (player, events) = silent();
	player.send(Command::Load(vec![tagged, short])).unwrap();
	player.send(Command::Play).unwrap();
	let start = Instant::now();

	// The mp3 plays to its end with its tag in front, and its end starts
	// the second track. No command asks for that.
	let mut moved = false;
	loop {
		match next(&events) {
			Event::Track(1) => break,
			Event::Position(at) => moved |= at > Duration::ZERO,
			Event::Error(error) => panic!("{error}"),
			_ => {}
		}
	}
	assert!(moved, "no position event while the first track played");
	// The audio is pulled no faster than a device would pull it, so an end
	// before the fixture's one second means the track was cut short.
	assert!(start.elapsed() >= Duration::from_millis(900));
	assert_eq!(next(&events), Event::State(State::Playing));
	assert_eq!(next(&events), Event::Position(Duration::ZERO));

	// The end of the last track leaves the player stopped at zero.
	wait(&events, |e| {
		(*e == Event::State(State::Stopped)).then_some(())
	});
	assert_eq!(next(&events), Event::Position(Duration::ZERO));
	quiet(&events);
}

#[test]
fn jump() {
	let dir = common::tmp("jump");
	// The last file is short, so its end comes inside the test.
	let queue: Vec<_> = [("a.wav", 2_000), ("b.wav", 2_000), ("c.wav", 300)]
		.map(|(name, ms)| wav(dir.join(name), ms))
		.into();
	let (player, events) = silent();
	let send = |command| player.send(command).unwrap();
	assert_eq!(next(&events), Event::Volume(1.0));
	send(Command::Load(queue));
	assert_eq!(next(&events), Event::Track(0));
	// What follows the place a jump names: the state and the track's start.
	let started = || {
		assert_eq!(next(&events), Event::State(State::Playing));
		assert_eq!(next(&events), Event::Position(Duration::ZERO));
	};

	// A place past the end sends nothing, so the next event belongs to the
	// command after.
	send(Command::Jump(3));
	send(Command::VolumeDown);
	assert!(matches!(next(&events), Event::Volume(_)));

	// A jump from stopped plays the track it names.
	send(Command::Jump(1));
	assert_eq!(next(&events), Event::Track(1));
	started();
	assert!(wait(&events, position) > Duration::ZERO);

	// A jump from paused plays too, and one to the current track starts it
	// again.
	send(Command::Pause);
	wait(&events, |e| {
		(*e == Event::State(State::Paused)).then_some(())
	});
	wait(&events, position);
	send(Command::Jump(1));
	assert_eq!(next(&events), Event::Track(1));
	started();

	// A jump while a track plays cuts it off. The last track is now the
	// current one, so its end stops the player and starts no other track.
	send(Command::Jump(2));
	wait(&events, |e| (*e == Event::Track(2)).then_some(()));
	started();
	loop {
		match next(&events) {
			Event::State(State::Stopped) => break,
			Event::Position(_) => {}
			other => panic!("{other:?}"),
		}
	}
	assert_eq!(next(&events), Event::Position(Duration::ZERO));
}

#[test]
fn missing_file() {
	let dir = common::tmp("missing_file");
	// The first file was never written.
	let queue = vec![dir.join("gone.mp3"), wav(dir.join("a.wav"), 300)];
	let (player, events) = silent();
	player.send(Command::Load(queue)).unwrap();
	wait(&events, |e| (*e == Event::Track(0)).then_some(()));

	// Play skips the missing file and lands on the next track. The error
	// comes after that track's start, and its text ends with the missing
	// file's name.
	player.send(Command::Play).unwrap();
	assert_eq!(next(&events), Event::Track(1));
	assert_eq!(next(&events), Event::State(State::Playing));
	assert_eq!(next(&events), Event::Position(Duration::ZERO));
	assert!(matches!(next(&events), Event::Error(e) if e.ends_with(": gone.mp3")));
}

#[test]
fn decode_reason_first() {
	let dir = common::tmp("decode_reason_first");
	// A folder is no file, the second file was never written, and the
	// decoder refuses the third.
	let queue = ["dir.mp3", "gone.mp3", "bad.m4a", "a.wav"].map(|name| dir.join(name));
	fs::create_dir(&queue[0]).unwrap();
	fs::write(&queue[2], "not audio").unwrap();
	wav(queue[3].clone(), 300);
	let (player, events) = silent();
	player.send(Command::Load(queue.into())).unwrap();
	wait(&events, |e| (*e == Event::Track(0)).then_some(()));

	// Play skips all three and sends one error for each, in the queue's
	// order. Each text is the reason and then the file's name.
	player.send(Command::Play).unwrap();
	assert_eq!(next(&events), Event::Track(3));
	assert_eq!(next(&events), Event::State(State::Playing));
	assert_eq!(next(&events), Event::Position(Duration::ZERO));
	assert_eq!(
		next(&events),
		Event::Error("not a file: dir.mp3".to_owned())
	);
	for name in ["gone.mp3", "bad.m4a"] {
		let Event::Error(text) = next(&events) else {
			panic!("no error for {name}");
		};
		let reason = text.strip_suffix(&format!(": {name}"));
		assert!(reason.is_some_and(|r| !r.is_empty()), "{text}");
		assert!(!text.starts_with(name), "{text}");
	}
}

#[test]
fn stall() {
	let dir = common::tmp("stall");
	let queue: Vec<_> = ["a.wav", "b.wav"]
		.map(|name| wav(dir.join(name), 12_000))
		.into();
	let (rig, player, events) = rigged();
	player.send(Command::Load(queue)).unwrap();
	player.send(Command::Play).unwrap();
	wait(&events, |e| {
		(*e == Event::State(State::Playing)).then_some(())
	});
	let before = past(&events, Duration::ZERO);

	// The output stops pulling. Each command that used to wait for the
	// output is answered, and so is the volume key sent behind it, before
	// the player gives the device up.
	rig.stall(true);
	let answers = |commands: &[Command]| {
		for command in commands.iter().cloned().chain([Command::VolumeDown]) {
			player.send(command).unwrap();
		}
		let mut got = vec![];
		loop {
			match next(&events) {
				Event::Volume(_) => return got,
				Event::NoDevice => panic!("no device after {got:?}"),
				event => got.push(event),
			}
		}
	};
	let seeked = answers(&[Command::Forward]);
	assert!(
		seeked
			.iter()
			.filter_map(position)
			.any(|at| at >= before + SEEK),
		"{seeked:?}"
	);
	assert!(answers(&[Command::Next]).contains(&Event::Track(1)));
	let played = Instant::now();
	let again = answers(&[Command::Stop, Command::Play]);
	assert!(again.contains(&Event::State(State::Stopped)), "{again:?}");
	assert!(again.ends_with(&[
		Event::State(State::Playing),
		Event::Position(Duration::ZERO)
	]));

	// The position stands still, and the player gives the device up: the
	// no-device event, and then the error that says why. The player waits
	// for 5 seconds of its ticks from the play. The test asks for 4, which
	// leaves room under that.
	let gave_up = (0..PATIENCE).any(|_| match next(&events) {
		Event::Position(at) => {
			assert_eq!(at, Duration::ZERO);
			false
		}
		Event::NoDevice => true,
		other => panic!("{other:?}"),
	});
	assert!(gave_up, "the player kept a stalled device");
	assert!(played.elapsed() >= Duration::from_secs(4));
	let error = "sound device: stalled, playing silent";
	assert_eq!(next(&events), Event::Error(error.into()));

	// The track plays on with no sound. Nothing but the position comes, and
	// it moves again.
	let moved = past(&events, Duration::ZERO);
	// The silent output has no stall switch, so the rig's stalls nothing
	// now and no second no-device event can come. One chunk can be on its
	// way when a switch turns, so the position has to move twice.
	rig.stall(false);
	rig.stall(true);
	past(&events, past(&events, moved));
}

#[test]
fn lost_device() {
	let dir = common::tmp("lost_device");
	let (rig, player, events) = rigged();
	let queue = vec![wav(dir.join("a.wav"), 12_000)];
	player.send(Command::Load(queue)).unwrap();
	player.send(Command::Play).unwrap();
	wait(&events, |e| {
		(*e == Event::State(State::Playing)).then_some(())
	});
	past(&events, Duration::ZERO);
	// What the player has sent by the time it answers a volume key, less the
	// position events. A device's error is on the audio thread's channel
	// before the key is sent, so what it brings comes first.
	let heard = || {
		player.send(Command::VolumeDown).unwrap();
		let mut got = vec![];
		loop {
			match next(&events) {
				Event::Volume(_) => return got,
				Event::Position(_) => {}
				event => got.push(event),
			}
		}
	};
	let error = |got: &[Event]| match got {
		[Event::Error(e)] if e.starts_with("sound device: ") => e.clone(),
		other => panic!("{other:?}"),
	};

	// A change of the default output is no error.
	rig.fail(Fault::Changed);
	assert_eq!(heard(), []);

	// The same error three times over is sent once.
	for _ in 0..3 {
		rig.fail(Fault::Glitch);
	}
	let glitch = error(&heard());

	// An error with another text is sent though the first one's five
	// seconds are not up.
	rig.fail(Fault::Invalidated);
	assert_ne!(error(&heard()), glitch);

	// A lost device: the no-device event, and then the error that says why.
	rig.fail(Fault::Lost);
	let lost = Event::Error("sound device: lost, playing silent".into());
	assert_eq!(heard(), [Event::NoDevice, lost]);

	// The track plays on with no sound, so the position keeps moving.
	past(&events, past(&events, Duration::ZERO));

	// No device is left, so a second loss brings nothing.
	rig.fail(Fault::Lost);
	assert_eq!(heard(), []);
}

#[test]
fn slow_source() {
	// Longer than the 5 seconds of ticks an output may pull nothing before
	// the player takes it for stalled.
	const BLOCK: Duration = Duration::from_secs(6);
	let dir = common::tmp("slow_source");
	let (rig, player, events) = rigged();
	let queue = vec![wav(dir.join("a.wav"), 12_000)];
	player.send(Command::Load(queue)).unwrap();
	player.send(Command::Play).unwrap();
	wait(&events, |e| {
		(*e == Event::State(State::Playing)).then_some(())
	});
	let mut held = past(&events, Duration::ZERO);

	// The track's source blocks, and the output pulls on. A pull that was on
	// its way can still move the position, so the source has blocked once
	// two positions in a row are the same.
	rig.slow(true);
	let blocked = Instant::now();
	let stood = (0..PATIENCE).any(|_| match next(&events) {
		Event::Position(at) if at == held => true,
		Event::Position(at) => {
			held = at;
			false
		}
		other => panic!("{other:?}"),
	});
	assert!(stood, "the position moves through a blocked source");

	// The output asks for the audio all the while, so a slow source is no
	// stall and the player keeps its device. Nothing comes but the position,
	// and it stands.
	while blocked.elapsed() < BLOCK {
		assert_eq!(next(&events), Event::Position(held));
	}

	// A key is answered while the source is still blocked.
	player.send(Command::VolumeDown).unwrap();
	let answered = (0..PATIENCE).any(|_| match next(&events) {
		Event::Volume(_) => true,
		event => {
			assert_eq!(event, Event::Position(held));
			false
		}
	});
	assert!(answered, "no answer to a key while the source is blocked");
	assert_eq!(next(&events), Event::Position(held));

	// The source gives its audio again, and the track plays on.
	rig.slow(false);
	past(&events, held);
}

#[test]
fn pull_panic() {
	let dir = common::tmp("pull_panic");
	let (rig, player, events) = rigged();
	let queue = vec![wav(dir.join("a.wav"), 12_000)];
	player.send(Command::Load(queue)).unwrap();
	player.send(Command::Play).unwrap();
	wait(&events, |e| {
		(*e == Event::State(State::Playing)).then_some(())
	});
	past(&events, Duration::ZERO);

	// A pull panics inside the track's source and never returns, and the
	// output pulls nothing after it. A pull that still counted as inside
	// the source would pass for a slow read, which stalls nothing. So the
	// player gives the device up: the no-device event, and then the error
	// that says why.
	rig.panic();
	let gave_up = (0..PATIENCE).any(|_| match next(&events) {
		Event::Position(_) => false,
		Event::NoDevice => true,
		other => panic!("{other:?}"),
	});
	assert!(gave_up, "a pull that panicked still counts as inside");
	let error = "sound device: stalled, playing silent";
	assert_eq!(next(&events), Event::Error(error.into()));
}

#[test]
fn position_capped() {
	const LENGTH: Duration = Duration::from_secs(6);
	let dir = common::tmp("position_capped");
	let (player, events) = silent();
	let send = |command| player.send(command).unwrap();
	send(Command::Load(vec![wav(dir.join("a.wav"), 6_000)]));
	send(Command::Play);
	wait(&events, |e| {
		(*e == Event::State(State::Playing)).then_some(())
	});

	// The seeks run while paused, so the position moves by nothing but the
	// step. Two steps from a pause near the start pass the track's end, and
	// the position rests at its length.
	send(Command::Pause);
	wait(&events, |e| {
		(*e == Event::State(State::Paused)).then_some(())
	});
	wait(&events, position);
	send(Command::Forward);
	wait(&events, position);
	send(Command::Forward);
	let end = wait(&events, position);
	assert!(end <= LENGTH && near(end, LENGTH), "{end:?}");

	// The track ends once it plays, and no position on the way is past its
	// length.
	send(Command::Play);
	loop {
		match next(&events) {
			Event::State(State::Stopped) => break,
			Event::Position(at) => assert!(at <= LENGTH, "{at:?}"),
			_ => {}
		}
	}
}

#[test]
fn route_seek_end() {
	let dir = common::tmp("route_seek_end");
	// Each file is longer than one seek step and shorter than two.
	let queue: Vec<_> = ["a.wav", "b.wav"]
		.map(|name| wav(dir.join(name), 6_000))
		.into();
	let (player, events) = silent();
	let send = |command| player.send(command).unwrap();
	send(Command::Load(queue));
	send(Command::Play);
	wait(&events, |e| {
		(*e == Event::State(State::Playing)).then_some(())
	});

	// Two steps from the start pass the end of the track, which ends it. The
	// next track starts with no key, long before the first one would have
	// played out.
	let seeked = Instant::now();
	send(Command::Forward);
	send(Command::Forward);
	wait(&events, |e| (*e == Event::Track(1)).then_some(()));
	assert!(seeked.elapsed() < Duration::from_secs(3));
	assert_eq!(next(&events), Event::State(State::Playing));
	assert_eq!(next(&events), Event::Position(Duration::ZERO));

	// The same seek in the last track stops the player.
	let seeked = Instant::now();
	send(Command::Forward);
	send(Command::Forward);
	wait(&events, |e| {
		(*e == Event::State(State::Stopped)).then_some(())
	});
	assert!(seeked.elapsed() < Duration::from_secs(3));
	assert_eq!(next(&events), Event::Position(Duration::ZERO));

	// A stopped player has no track to seek in. The seek sends nothing, so
	// the next event belongs to the command after.
	send(Command::Forward);
	send(Command::VolumeDown);
	assert!(matches!(next(&events), Event::Volume(_)));
}

#[test]
fn route_slow_start() {
	// Longer than the 5 seconds of ticks an output may pull nothing before
	// the player takes it for stalled.
	const BLOCK: Duration = Duration::from_secs(6);
	let dir = common::tmp("route_slow_start");
	let queue: Vec<_> = ["a.wav", "b.wav"]
		.map(|name| wav(dir.join(name), 12_000))
		.into();
	let (rig, player, events) = rigged();
	player.send(Command::Load(queue)).unwrap();
	player.send(Command::Play).unwrap();
	wait(&events, |e| {
		(*e == Event::State(State::Playing)).then_some(())
	});
	let mut held = past(&events, Duration::ZERO);

	// The first track's source blocks. It has blocked once two positions in
	// a row are the same.
	rig.slow(true);
	let stood = (0..PATIENCE).any(|_| match next(&events) {
		Event::Position(at) if at == held => true,
		Event::Position(at) => {
			held = at;
			false
		}
		other => panic!("{other:?}"),
	});
	assert!(stood, "the position moves through a blocked source");

	// A key starts the next track during the wait, and it is answered.
	player.send(Command::Next).unwrap();
	let started = Instant::now();
	wait(&events, |e| (*e == Event::Track(1)).then_some(()));
	assert_eq!(next(&events), Event::State(State::Playing));
	assert_eq!(next(&events), Event::Position(Duration::ZERO));

	// The source still blocks, so the new track gives no audio either. The
	// output asks for it all the while, so that is no stall and the player
	// keeps its device. Nothing comes but the position, and it stands at the
	// new track's start.
	while started.elapsed() < BLOCK {
		assert_eq!(next(&events), Event::Position(Duration::ZERO));
	}

	// The source gives its audio again, and the new track plays on.
	rig.slow(false);
	past(&events, Duration::ZERO);
}

#[cfg(unix)]
#[test]
fn play_not_file() {
	let dir = common::tmp("play_not_file");
	// A named pipe with no writer. An open of it for reading never returns.
	let pipe = dir.join("pipe.mp3");
	let made = std::process::Command::new("mkfifo")
		.arg(&pipe)
		.status()
		.unwrap();
	assert!(made.success());
	let queue = vec![pipe, wav(dir.join("a.wav"), 300)];
	let (player, events) = silent();
	player.send(Command::Load(queue)).unwrap();
	wait(&events, |e| (*e == Event::Track(0)).then_some(()));

	// Play skips the pipe as it skips a file it can't open, and lands on the
	// next track. The error comes after that track's start, and its text
	// ends with the pipe's name. A player that waited on the pipe would
	// send nothing, and the wait for its event would run out.
	player.send(Command::Play).unwrap();
	assert_eq!(next(&events), Event::Track(1));
	assert_eq!(next(&events), Event::State(State::Playing));
	assert_eq!(next(&events), Event::Position(Duration::ZERO));
	assert!(matches!(next(&events), Event::Error(e) if e.ends_with(": pipe.mp3")));
}

#[test]
fn listen() {
	let dir = common::tmp("listen");
	let (player, events) = silent();
	let send = |command| player.send(command).unwrap();
	send(Command::Load(vec![sine(dir.join("a.wav"), 4_000)]));
	send(Command::Listen(true));
	send(Command::Play);
	let played = Instant::now();

	// Every sample event carries the file's own rate and channels, in whole
	// frames with the left sample first. The answer is how many frames it
	// holds, and whether any of it is sound.
	let heard = |event: &Event| match event {
		Event::Samples {
			rate,
			channels,
			samples,
		} => {
			assert_eq!((*rate, *channels), (44_100, 2));
			let whole = samples
				.chunks(2)
				.all(|frame| matches!(frame, [left, right] if *left == -*right));
			assert!(whole, "a frame is cut short or out of step");
			Some((samples.len() / 2, samples.iter().any(|s| *s != 0.0)))
		}
		_ => None,
	};

	// The track's sound comes within half a second of the play.
	wait(&events, |e| heard(e).filter(|(_, sound)| *sound));
	assert!(played.elapsed() < Duration::from_millis(500));

	// Two seconds at 60 events a second are 120 events, and they hold two
	// seconds of the track between them.
	let end = Instant::now() + Duration::from_secs(2);
	let (mut count, mut frames) = (0, 0);
	while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
		if let Some((held, _)) = heard(&event) {
			count += 1;
			frames += held;
		}
	}
	assert!((100..=140).contains(&count), "{count} events");
	assert!((79_380..=97_020).contains(&frames), "{frames} frames");
}

#[test]
fn listen_quiet() {
	let dir = common::tmp("listen_quiet");
	let (player, events) = silent();
	let send = |command| player.send(command).unwrap();
	let sound =
		|e: &Event| samples(e).and_then(|held| held.iter().any(|s| *s != 0.0).then_some(()));
	send(Command::Load(vec![sine(dir.join("a.wav"), 4_000)]));

	// A track that plays with nobody listening sends no samples.
	send(Command::Play);
	deaf(&events);
	send(Command::Listen(true));
	wait(&events, sound);

	// A paused track gives silence for a second, so what draws the samples
	// falls to rest, and then nothing. The test allows half a second each
	// side of that.
	let paused = Instant::now();
	send(Command::Pause);
	let end = paused + Duration::from_millis(1_500) + QUIET;
	let mut last = None;
	while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
		if let Some(samples) = samples(&event) {
			last = Some((paused.elapsed(), samples.iter().all(|s| *s == 0.0)));
		}
	}
	let (at, still) = last.expect("no samples after the pause");
	assert!(still, "the last samples of a paused track are sound");
	assert!(
		at > Duration::from_millis(500),
		"the samples stop at {at:?}"
	);
	assert!(at < Duration::from_millis(1_500), "samples at {at:?}");

	// The samples come back with the sound.
	send(Command::Play);
	wait(&events, sound);

	// Once the player has heard that nobody listens, it sends no more. The
	// volume event shows that it has.
	send(Command::Listen(false));
	send(Command::VolumeDown);
	wait(&events, |e| matches!(e, Event::Volume(_)).then_some(()));
	deaf(&events);
}

#[test]
fn listen_bursts() {
	// A sound device pulls its whole buffer at once. rodio 0.23.0 asks a
	// device for the power of two nearest a twentieth of a second, which at
	// 44100 Hz is 2048 frames, about every 46 ms (`stream.rs:209-216`). The
	// rig pulls the same way, and no device is opened.
	let dir = common::tmp("listen_bursts");
	let (rig, player, events) = rigged();
	rig.burst(2048);
	let send = |command| player.send(command).unwrap();
	send(Command::Load(vec![sine(dir.join("a.wav"), 4_000)]));
	send(Command::Listen(true));
	send(Command::Play);
	let sound =
		|e: &Event| samples(e).and_then(|held| held.iter().any(|s| *s != 0.0).then_some(()));
	wait(&events, sound);

	// A sixtieth of a second of the track is 735 frames. Over two seconds,
	// 60 events a second each hold about that much, so each one is a new
	// picture. An event counts as full from half of it to twice it. The few
	// that may fall outside come from the output's own timing, where an
	// event finds the next burst late or makes up for one.
	let end = Instant::now() + Duration::from_secs(2);
	let (mut count, mut full, mut frames) = (0, 0, 0);
	while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
		if let Some(held) = samples(&event) {
			count += 1;
			frames += held.len() / 2;
			full += usize::from((368..=1_470).contains(&(held.len() / 2)));
		}
	}
	assert!((100..=140).contains(&count), "{count} events");
	assert!(full >= 100, "{full} of {count} events hold a frame's time");
	assert!((79_380..=97_020).contains(&frames), "{frames} frames");
}

/// A `sine` file with part of its sound made silent: every frame from
/// `from` ms to `to` ms is zeros.
fn hush(file: &PathBuf, from: usize, to: usize) {
	let mut bytes = fs::read(file).unwrap();
	// `sine` writes a header of 44 bytes, then 4 bytes a frame, 44 frames
	// to a millisecond.
	let at = |ms: usize| 44 + 4 * 44 * ms;
	bytes[at(from)..at(to)].fill(0);
	fs::write(file, bytes).unwrap();
}

#[test]
fn listen_end_pause() {
	let dir = common::tmp("listen_end_pause");
	let (player, events) = silent();
	let send = |command| player.send(command).unwrap();
	let sound =
		|e: &Event| samples(e).and_then(|held| held.iter().any(|s| *s != 0.0).then_some(()));
	send(Command::Load(vec![sine(dir.join("a.wav"), 4_000)]));
	send(Command::Listen(true));
	send(Command::Play);
	wait(&events, sound);

	// A paused track gives silence for a second, and then one event that
	// says the sound is over. Nothing comes after it. The test allows half
	// a second each side of the second.
	let paused = Instant::now();
	send(Command::Pause);
	let end = paused + Duration::from_millis(1_500) + QUIET;
	let (mut tail, mut over) = (0, vec![]);
	while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
		if samples(&event).is_some() {
			assert!(over.is_empty(), "samples after the sound is over");
			tail += 1;
		} else if event == Event::Quiet {
			over.push(paused.elapsed());
		} else {
			assert!(over.is_empty(), "{event:?} after the sound is over");
		}
	}
	// A second at 60 events a second.
	assert!((30..=90).contains(&tail), "{tail} events of silence");
	let [at] = over[..] else {
		panic!("the sound is over {} times", over.len());
	};
	assert!(
		at > Duration::from_millis(500),
		"the sound is over at {at:?}"
	);
	assert!(at < Duration::from_millis(1_500), "over at {at:?}");
}

#[test]
fn listen_end_stop() {
	let dir = common::tmp("listen_end_stop");
	let queue = vec![sine(dir.join("a.wav"), 4_000), sine(dir.join("b.wav"), 300)];
	let (player, events) = silent();
	let send = |command| player.send(command).unwrap();
	let sound =
		|e: &Event| samples(e).and_then(|held| held.iter().any(|s| *s != 0.0).then_some(()));
	let stopped = || {
		wait(&events, |e| {
			assert_ne!(*e, Event::Quiet, "the sound is over before the stop");
			(*e == Event::State(State::Stopped)).then_some(())
		})
	};
	// What follows a stop for `QUIET`: how many events say the sound is
	// over. No sample event with frames is among them.
	let after = || {
		let end = Instant::now() + QUIET;
		let mut over = 0;
		while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
			assert!(
				samples(&event).is_none_or(<[f32]>::is_empty),
				"samples after a stop"
			);
			over += usize::from(event == Event::Quiet);
		}
		over
	};
	send(Command::Load(queue));

	// With nobody listening, neither a pause nor a stop says the sound is
	// over.
	send(Command::Play);
	send(Command::Pause);
	send(Command::Stop);
	stopped();
	assert_eq!(after(), 0);

	// A stop ends the samples at once, with no second of silence, and says
	// once that the sound is over.
	send(Command::Listen(true));
	send(Command::Play);
	wait(&events, sound);
	send(Command::Stop);
	stopped();
	assert_eq!(after(), 1);

	// A UI that stops listening while a track plays is told nothing, then
	// or at the stop after it.
	send(Command::Play);
	wait(&events, sound);
	send(Command::Listen(false));
	send(Command::Stop);
	stopped();
	assert_eq!(after(), 0);

	// The end of the last track does the same as a stop.
	send(Command::Listen(true));
	send(Command::Next);
	send(Command::Play);
	wait(&events, sound);
	stopped();
	assert_eq!(after(), 1);
}

#[test]
fn listen_end_playing() {
	// The track is 400 ms of sound and two seconds of silence, twice over.
	let dir = common::tmp("listen_end_playing");
	let file = sine(dir.join("a.wav"), 4_800);
	hush(&file, 400, 2_400);
	hush(&file, 2_800, 4_800);
	let (rig, player, events) = rigged();
	let send = |command| player.send(command).unwrap();
	let sound = |e: &Event| samples(e).is_some_and(|held| held.iter().any(|s| *s != 0.0));
	// The next event of a playing track. None says the sound is over.
	let playing = || {
		let event = next(&events);
		assert_ne!(event, Event::Quiet, "the sound is over while a track plays");
		event
	};
	send(Command::Load(vec![file]));
	send(Command::Listen(true));
	send(Command::Play);
	while !sound(&playing()) {}

	// An output that pulls late leaves the tap empty, and the sample events
	// go out empty. The sound is not over.
	rig.stall(true);
	while !samples(&playing()).is_some_and(<[f32]>::is_empty) {}
	rig.stall(false);

	// The track's own silence outlasts the second of sample events, so they
	// stop. The position events go on. The sound is not over, and the
	// samples come back with it.
	let mut last = Instant::now();
	let mut gap = Duration::ZERO;
	loop {
		let event = playing();
		if samples(&event).is_some() {
			gap = gap.max(last.elapsed());
			last = Instant::now();
		}
		if gap > QUIET && sound(&event) {
			break;
		}
	}

	// The sample events stop again in the second silence. A pause there has
	// no silence left to send, so it says at once that the sound is over,
	// and no sample event comes first.
	let mut last = Instant::now();
	while last.elapsed() < QUIET {
		if samples(&playing()).is_some() {
			last = Instant::now();
		}
	}
	send(Command::Pause);
	wait(&events, |e| {
		(*e == Event::State(State::Paused)).then_some(())
	});
	let paused = Instant::now();
	wait(&events, |e| {
		assert!(samples(e).is_none(), "samples after a silent pause");
		(*e == Event::Quiet).then_some(())
	});
	assert!(paused.elapsed() < Duration::from_millis(500));
}

#[test]
fn listen_end_load() {
	// The second track is 200 ms of sound and then silence.
	let dir = common::tmp("listen_end_load");
	let queue = vec![
		sine(dir.join("a.wav"), 6_000),
		sine(dir.join("b.wav"), 4_000),
	];
	hush(&queue[1], 200, 4_000);
	let (player, events) = silent();
	let send = |command| player.send(command).unwrap();
	let sound = |e: &Event| samples(e).is_some_and(|held| held.iter().any(|s| *s != 0.0));
	// The next event around a pick. None says the sound is over.
	let playing = || {
		let event = next(&events);
		assert_ne!(event, Event::Quiet, "the sound is over on a pick");
		event
	};
	send(Command::Load(queue.clone()));
	send(Command::Listen(true));
	send(Command::Play);
	while !sound(&playing()) {}

	// The UI sends a pick as a `Load` and then a `Jump`. The `Load` stops the
	// track that plays and the `Jump` starts the picked one, and the sound is
	// not over between them.
	send(Command::Load(queue.clone()));
	send(Command::Jump(1));
	while playing() != Event::Track(1) {}
	while !sound(&playing()) {}

	// The picked track goes silent, and its sample events stop a second
	// later. A pick there has no sound behind it, and it still isn't the end
	// of the sound.
	let mut last = Instant::now();
	while last.elapsed() < QUIET {
		if samples(&playing()).is_some() {
			last = Instant::now();
		}
	}
	send(Command::Load(queue.clone()));
	send(Command::Jump(0));
	while playing() != Event::State(State::Playing) {}
	while !sound(&playing()) {}

	// A `Load` with nothing behind it gives silence, as a pause does. A stop
	// in that silence ends it at once and says once that the sound is over.
	send(Command::Load(queue.clone()));
	while playing() != Event::State(State::Stopped) {}
	while samples(&playing()).is_none() {}
	let stopped = Instant::now();
	send(Command::Stop);
	wait(&events, |e| (*e == Event::Quiet).then_some(()));
	assert!(stopped.elapsed() < Duration::from_millis(500));
	let end = Instant::now() + QUIET;
	while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
		assert!(
			samples(&event).is_none_or(<[f32]>::is_empty),
			"samples after a stop"
		);
		assert_ne!(event, Event::Quiet, "the sound is over twice");
	}

	// Left alone, the silence lasts the second a pause's does, and then one
	// event says the sound is over. Nothing comes after it. The test allows
	// half a second each side of the second.
	send(Command::Play);
	while !sound(&playing()) {}
	let loaded = Instant::now();
	send(Command::Load(queue));
	let end = loaded + Duration::from_millis(1_500) + QUIET;
	let (mut tail, mut over) = (0, vec![]);
	while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
		if samples(&event).is_some() {
			assert!(over.is_empty(), "samples after the sound is over");
			tail += 1;
		} else if event == Event::Quiet {
			over.push(loaded.elapsed());
		} else {
			assert!(over.is_empty(), "{event:?} after the sound is over");
		}
	}
	// A second at 60 events a second.
	assert!((30..=90).contains(&tail), "{tail} events of silence");
	let [at] = over[..] else {
		panic!("the sound is over {} times", over.len());
	};
	assert!(
		at > Duration::from_millis(500),
		"the sound is over at {at:?}"
	);
	assert!(at < Duration::from_millis(1_500), "over at {at:?}");
}

#[test]
fn tap_full() {
	// A track whose samples say where they come from: the left sample of
	// frame `n` is `n / 8` at 16-bit scale. `sine` writes a header of 44
	// bytes and then 4 bytes a frame.
	let dir = common::tmp("tap_full");
	let file = sine(dir.join("a.wav"), 4_000);
	let mut bytes = fs::read(&file).unwrap();
	for (n, frame) in bytes[44..].as_chunks_mut::<4>().0.iter_mut().enumerate() {
		frame[..2].copy_from_slice(&((n / 8) as i16).to_le_bytes());
	}
	fs::write(&file, bytes).unwrap();
	// The frames of a sample event: the first one's place in the track, to
	// the 8 frames a sample tells apart, and how many there are.
	let frames = |event: &Event| {
		let held = samples(event).filter(|held| !held.is_empty())?;
		Some(((held[0] * 32768.0).round() as usize * 8, held.len() / 2))
	};

	// The player's events are sent on its audio thread, so an event that
	// waits on this lock holds that thread up. The output pulls the track
	// all the while.
	let gate = std::sync::Arc::new(std::sync::Mutex::new(()));
	let (tx, events) = mpsc::channel();
	let held = gate.clone();
	let player = player::spawn(Output::Silent, move |event| {
		let _ = tx.send(event);
		drop(held.lock());
	});
	let send = |command| player.send(command).unwrap();
	send(Command::Load(vec![file]));
	send(Command::Listen(true));
	send(Command::Play);
	let opening = wait(&events, frames);

	// The audio thread is held for a second. The tap holds a quarter second
	// of the track, so it fills in the first quarter of the hold. `before`
	// is where the last event before the hold ended. That is the opening
	// event when the audio thread stops at the lock before it sends more
	// samples.
	let hold = gate.lock().unwrap();
	std::thread::sleep(Duration::from_secs(1));
	let (start, count) = events
		.try_iter()
		.filter_map(|event| frames(&event))
		.last()
		.unwrap_or(opening);
	let before = start + count;
	drop(hold);

	// The first event after the hold is the tap's newest sound and not what
	// it held when it filled, which is the quarter second that follows
	// `before`. So it starts well past that, here by another quarter second.
	// It holds all the tap does but the tenth of a second a take leaves
	// behind: 11025 frames less 4410.
	let (first, count) = wait(&events, frames);
	assert!(first > before + 22_050, "{first} follows {before}");
	assert_eq!(count, 6_615);
}
