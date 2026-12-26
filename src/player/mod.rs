//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	collections::VecDeque,
	fs::{self, File},
	io::BufReader,
	path::{Path, PathBuf},
	sync::{
		Arc, Mutex, MutexGuard, PoisonError, TryLockError, Weak,
		atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
		mpsc::{self, Receiver, RecvTimeoutError, Sender},
	},
	thread,
	time::{Duration, Instant},
};

use rodio::{
	ChannelCount, CpalError, CpalErrorKind, Decoder, DeviceSinkBuilder, DeviceTrait,
	MixerDeviceSink, Sample, SampleRate, Source,
	cpal::{self, traits::HostTrait},
	queue::SourcesQueueOutput,
	source::{EmptyCallback, SeekError},
	stream::DeviceSinkError,
};

/// How far one seek command jumps.
const SEEK_STEP: Duration = Duration::from_secs(5);

/// How far one volume command moves, in percent.
const VOLUME_STEP: u8 = 5;

/// The time between two position events while a track plays.
const TICK: Duration = Duration::from_millis(250);

/// How long the output may pull no audio while a track plays before the
/// player takes its sound device for stalled. A stall comes with no error,
/// and a slow device takes a moment to start pulling. Giving a device up
/// can't be undone while vibez runs, so the wait leans long. Nobody has timed
/// a slow device here, so the number may need tuning.
const STALL: Duration = Duration::from_secs(5);

/// How long the same error of the sound device stays unsent after it goes
/// out once.
const REPEAT: Duration = Duration::from_secs(5);

/// How many sample events go out a second while the UI listens. It is the
/// rate the visualizer draws at.
const FPS: u32 = 60;

/// The time between two sample events.
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / FPS as u64);

/// After a sample event the tap keeps back one `HELD`th of a second of sound
/// at most, a tenth. A sound device pulls its whole buffer at once, and
/// the tap hands that out a frame's time to an event, so up to one buffer
/// waits there. rodio 0.23.0 asks a device for the power of two nearest a
/// twentieth of a second of frames (`stream.rs:209-216`), which is always
/// under a fifteenth. The rest is room for bursts that come late. Where the
/// system holds timers back, as macOS does for a process at the utility
/// priority, the bursts come in clumps, and a tap that kept back a fifteenth
/// ran dry between them. Sound over a tenth is late, and it goes out with
/// the next event. No source gives this number. It is chosen here from runs
/// at that priority on the output that stands in for a device, where a tenth
/// left few events short.
const HELD: u32 = 10;

/// How long the sample events go on after the last sample that isn't zero,
/// so what draws them can fall to rest.
const QUIET: Duration = Duration::from_secs(1);

/// What the UI asks of the player. It is plain data, so a later transport
/// can carry it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
	/// Replaces the queue. Its first track is loaded and nothing plays. The
	/// sample events of a track it cuts off go on as they do after a pause,
	/// so a `Jump` or a `Play` right behind it keeps them coming.
	Load(Vec<PathBuf>),
	Play,
	/// Holds the position. `Stop` goes back to the start of the track.
	Pause,
	Stop,
	Rewind,
	Forward,
	/// `Next` and `Previous` keep playing when a track plays. Otherwise they
	/// load the track, stopped. Both do nothing at the queue's ends.
	Next,
	Previous,
	/// Makes the track at this place in the queue the current one and plays
	/// it from its start, whatever the state was. A place past the end of
	/// the queue does nothing.
	Jump(usize),
	VolumeUp,
	VolumeDown,
	/// Turns the sample events on or off. The UI asks for them only while
	/// something draws them, so a player nobody listens to copies nothing.
	Listen(bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
	#[default]
	Stopped,
	Playing,
	Paused,
}

/// What the player tells the UI. Plain data, like `Command`.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
	/// The track at this place in the queue is now the current one.
	Track(usize),
	/// Sent on every change, and again each time a track starts.
	State(State),
	/// Sent about four times a second while a track plays, and after any
	/// command that moves the position.
	Position(Duration),
	/// From 0 to 1.
	Volume(f32),
	/// A file that won't play, a seek that failed, a sound device that
	/// can't be opened, is lost, or has stalled, or an error an open device
	/// reports. The same error of a device comes at most once in five
	/// seconds, and a change of the default output is no error.
	Error(String),
	/// The player has no sound device and runs with no sound. The device
	/// can't be opened, or it was lost or stalled while the player ran. It
	/// comes at most once, at the start or when the device goes, before the
	/// error that says why.
	NoDevice,
	/// The next sixtieth of a second of what the output pulled of the playing
	/// track. The samples are whole frames, each frame one sample for each
	/// of the `channels` in order, at the track's own `rate` and after the
	/// volume. They come 60 times a second after `Command::Listen(true)`.
	/// An output pulls in bursts, so the events hand a burst out in turn,
	/// each a sixtieth of a second of it. One holds less, or no samples,
	/// when the output has pulled no more, and one holds more when over a
	/// tenth of a second would wait. A paused track gives silence, and so
	/// does a track that a `Load` cut off. A player stopped any other way
	/// sends none. The events stop one second after the last sample that
	/// isn't zero, and come back with the next one.
	Samples {
		rate: u32,
		channels: u16,
		samples: Vec<f32>,
	},
	/// The sound is over, so what draws the samples can go idle. It comes
	/// right after a stop and after the end of the queue, with no sample
	/// event behind it, and after a pause once its second of silence has
	/// gone out. A pause with no silence left to send gets it at once. A
	/// `Load` that cuts a track off ends the sound as a pause does, with a
	/// second of silence that starts at the `Load`. A track that starts in
	/// that second keeps the events coming, so a `Load` with a `Jump` or a
	/// `Play` right behind it sends none. It comes only after
	/// `Command::Listen(true)`, and never while a track plays, however long
	/// that track is silent.
	Quiet,
}

/// Where the sound goes.
pub enum Output {
	/// The default sound device. When it can't be opened the player reports
	/// that and runs as `Silent`. It does the same when the open device is
	/// lost or stalls, and then the sound stays off until vibez starts again.
	Default,
	/// Nowhere. A thread pulls the audio at the speed a device would, so
	/// the position and the end of a track come when they would with sound.
	Silent,
	/// `Silent` with the switches of a `Rig`, so a test can stall the output,
	/// raise a device's error, slow a track's source, or make a pull panic
	/// with no device. The player takes it for a device, and gives it up for
	/// a plain `Silent` as it does a real one.
	Rigged(Rig),
}

/// The switches of a rigged output. A test keeps a clone and works them
/// while the player runs.
#[derive(Clone, Default)]
pub struct Rig {
	stalled: Arc<AtomicBool>,
	slowed: Arc<AtomicBool>,
	broken: Arc<AtomicBool>,
	/// How many frames the output pulls at a time, or 0 for a hundredth of
	/// a second of them.
	burst: Arc<AtomicU32>,
	/// What the audio crate would call with a device's error. The audio
	/// thread sets it when the output opens.
	report: Arc<Mutex<Option<Report>>>,
}

type Report = Box<dyn Fn(CpalError) + Send>;

impl Rig {
	/// Stops the output pulling audio, or lets it pull again.
	pub fn stall(&self, on: bool) {
		self.stalled.store(on, Ordering::Relaxed);
	}

	/// Makes the source of a track block, or lets it go on. While it is on,
	/// the output's pull goes into the source and doesn't return, as it
	/// does on a read of a file that hangs. The output itself runs on.
	pub fn slow(&self, on: bool) {
		self.slowed.store(on, Ordering::Relaxed);
	}

	/// Makes the output's next pull of a track's source panic, once. The
	/// thread that pulls dies with it, so the output pulls nothing after.
	pub fn panic(&self) {
		self.broken.store(true, Ordering::Relaxed);
	}

	/// Makes the output pull `frames` frames at a time, at the pace the track
	/// plays. A sound device pulls its whole buffer that way, where the
	/// silent output pulls a hundredth of a second.
	pub fn burst(&self, frames: u32) {
		self.burst.store(frames, Ordering::Relaxed);
	}

	/// Raises the error a sound device reports for `fault`. It takes the
	/// path a real device's error takes.
	pub fn fail(&self, fault: Fault) {
		let kind = match fault {
			Fault::Lost => CpalErrorKind::DeviceNotAvailable,
			Fault::Invalidated => CpalErrorKind::StreamInvalidated,
			Fault::Changed => CpalErrorKind::DeviceChanged,
			Fault::Glitch => CpalErrorKind::Xrun,
		};
		if let Some(report) = &*self.report.lock().unwrap() {
			report(kind.into());
		}
	}
}

/// The errors of a sound device that a `Rig` can raise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
	/// The device is not available.
	Lost,
	/// The stream is no longer valid.
	Invalidated,
	/// The default output changed, and the stream moved to it.
	Changed,
	/// A buffer ran dry or ran over.
	Glitch,
}

enum Msg {
	Command(Command),
	/// The track on the `n`th rodio player to play one has run out.
	Ended(u64),
	/// The open sound device reported an error of this kind, with this text.
	Device(CpalErrorKind, String),
	/// The UI dropped its sender.
	Quit,
}

/// Starts the audio thread and returns the sender of its commands. `notify`
/// runs on that thread, once for each event. The call returns when the
/// output is open, so anything the driver prints while the device opens
/// comes before the caller takes the terminal. An error the open device
/// reports later is an `Event::Error`, unless it only says that the default
/// output changed. A device that is lost or stalls sends `Event::NoDevice`
/// first.
pub fn spawn(output: Output, notify: impl Fn(Event) + Send + 'static) -> Sender<Command> {
	let (commands, from_ui) = mpsc::channel();
	let (tx, rx) = mpsc::channel();
	let (ready, opened) = mpsc::channel();
	// The audio thread waits on one channel, and std has no way to wait on
	// two. So this thread moves the UI's commands onto the channel that the
	// end of a track is sent on.
	let forward = tx.clone();
	thread::spawn(move || {
		for command in from_ui {
			if forward.send(Msg::Command(command)).is_err() {
				return;
			}
		}
		let _ = forward.send(Msg::Quit);
	});
	thread::spawn(move || {
		// The device handle isn't `Send` on every system, so it is made on
		// the thread that keeps it.
		let (sink, rig, error) = match output {
			Output::Default => match open(tx.clone()) {
				Ok(mut sink) => {
					sink.log_on_drop(false);
					(Some(sink), None, None)
				}
				Err(e) => (
					None,
					None,
					Some(format!("can't open the sound device: {e}")),
				),
			},
			Output::Silent => (None, None, None),
			Output::Rigged(rig) => {
				*rig.report.lock().unwrap() = Some(Box::new(report(tx.clone())));
				(None, Some(Arc::new(rig)), None)
			}
		};
		// No track plays on the first rodio player, so nothing pulls it.
		let (rodio, _) = rodio::Player::new();
		let _ = ready.send(());
		let mut audio = Audio {
			rodio,
			sink,
			rig,
			notify,
			tx,
			queue: vec![],
			at: 0,
			state: State::Stopped,
			volume: 100,
			started: 0,
			base: Duration::ZERO,
			pulls: Arc::default(),
			heard: None,
			stuck: Duration::ZERO,
			inside: Arc::default(),
			outs: vec![],
			told: vec![],
			listening: false,
			copy: Arc::default(),
			tap: None,
			sound: None,
			part: 0,
		};
		audio.turn(audio.volume);
		if let Some(error) = error {
			audio.emit(Event::NoDevice);
			audio.emit(Event::Error(error));
		}
		audio.run(&rx);
	});
	let _ = opened.recv();
	commands
}

// The audio crate's own call for the default device writes every error the
// open device reports to standard error, which is the TUI's screen by then.
// This is that call, `DeviceSinkBuilder::open_default_sink` of rodio 0.23.0,
// with a callback that sends each error to the audio thread: the default
// device first, then any other output device.
fn open(tx: Sender<Msg>) -> Result<MixerDeviceSink, DeviceSinkError> {
	let report = report(tx);
	DeviceSinkBuilder::from_default_device()
		.and_then(|builder| builder.with_error_callback(report.clone()).open_stream())
		.or_else(|first| {
			let Ok(devices) = cpal::default_host().output_devices() else {
				return Err(first);
			};
			devices
				.filter(|device| {
					device
						.description()
						.is_ok_and(|d| d.driver().is_some_and(|driver| driver != "null"))
				})
				.find_map(|device| {
					DeviceSinkBuilder::from_device(device)
						.and_then(|builder| {
							builder
								.with_error_callback(report.clone())
								.open_sink_or_fallback()
						})
						.ok()
				})
				.ok_or(first)
		})
}

// The callback the audio crate gets for the errors of the open device. It
// runs on a thread of the audio crate's, and a rig calls it too.
fn report(tx: Sender<Msg>) -> impl Fn(CpalError) + Clone + Send + 'static {
	move |e| {
		let _ = tx.send(Msg::Device(e.kind(), e.to_string()));
	}
}

// Stands in for a sound device. It ends when the player is dropped and its
// queue runs dry. On a rigged output it pulls nothing while the stall switch
// is on, it pulls the rig's burst at a time when the rig has one, and it ends
// when the audio thread drops the rig, as a device's stream ends with its
// handle.
fn drain(mut out: Pulled, rig: Option<Weak<Rig>>) {
	const CHUNK: Duration = Duration::from_millis(10);
	let mut due = Instant::now();
	loop {
		let mut chunk = CHUNK;
		match rig.as_ref().map(Weak::upgrade) {
			Some(None) => return,
			// The audio that wasn't pulled is not owed once the stall ends.
			Some(Some(rig)) if rig.stalled.load(Ordering::Relaxed) => due = Instant::now(),
			rig => {
				let rate = out.sample_rate().get();
				let burst = rig
					.flatten()
					.map_or(0, |rig| rig.burst.load(Ordering::Relaxed));
				let frames = if burst > 0 {
					chunk = Duration::from_secs(1) * burst / rate;
					burst
				} else {
					rate / 100
				};
				for _ in 0..(frames * u32::from(out.channels().get())).max(1) {
					if out.next().is_none() {
						return;
					}
				}
			}
		}
		due += chunk;
		thread::sleep(due.saturating_duration_since(Instant::now()));
	}
}

// The samples the output has pulled of one play that the audio thread has not
// sent yet. They are whole frames, at the rate and the channel count the
// track had when the play began. Each play has its own, so the samples of two
// tracks never mix.
struct Tap {
	rate: u32,
	channels: u16,
	/// How many samples it holds at most, a quarter second of them. A sound
	/// device pulls about a twentieth of a second at a time, and the audio
	/// thread takes a sixtieth of a second 60 times a second and leaves a
	/// tenth at most.
	room: usize,
	samples: Mutex<VecDeque<Sample>>,
}

impl Tap {
	fn new(rate: SampleRate, channels: ChannelCount) -> Self {
		let (rate, channels) = (rate.get(), channels.get());
		let room = (rate / 4) as usize * usize::from(channels);
		Self {
			rate,
			channels,
			room,
			samples: Mutex::new(VecDeque::with_capacity(room)),
		}
	}

	// The lock is never held across a pull, so a source that hangs can't
	// make the audio thread wait here.
	fn samples(&self) -> MutexGuard<'_, VecDeque<Sample>> {
		self.samples.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// Takes its oldest `frames` frames, or all it holds when that is fewer.
	/// It takes more when over a `HELD`th of a second would stay, so what it
	/// keeps back never grows past that. The room stays, so the output's
	/// thread never allocates.
	fn take(&self, frames: usize) -> Vec<Sample> {
		let channels = usize::from(self.channels);
		let mut samples = self.samples();
		let held = samples.len() / channels;
		let late = held.saturating_sub((self.rate / HELD) as usize);
		samples
			.drain(..frames.max(late).min(held) * channels)
			.collect()
	}

	/// Copies the `n`th sample the output pulled, a whole frame at a time.
	/// `frame` holds the frame so far. The track's first sample is pull 0,
	/// so a frame starts where `n` is a multiple of the channels, and a copy
	/// that starts partway through a frame waits for the next one. A full
	/// tap drops its oldest frame for the new one. The audio thread is held
	/// up then, and the newest sound is the one worth drawing when it runs
	/// again. The output never waits for it.
	fn keep(&self, frame: &mut Vec<Sample>, n: usize, sample: Sample) {
		let channels = usize::from(self.channels);
		if frame.is_empty() && !n.is_multiple_of(channels) {
			return;
		}
		frame.push(sample);
		if frame.len() == channels {
			let mut samples = self.samples();
			if samples.len() + channels > self.room {
				let oldest = channels.min(samples.len());
				samples.drain(..oldest);
			}
			samples.extend(frame.drain(..));
		}
	}
}

// The queue of one rodio player, as the output pulls it. It counts the pulls,
// so the player can tell an output that asks for no audio from a source that
// is slow to give it. The audio thread shares the queue, so it can free one
// that the output holds and doesn't pull.
struct Pulled {
	out: Arc<Mutex<SourcesQueueOutput>>,
	/// One more when a pull returns.
	pulls: Arc<AtomicUsize>,
	/// The pulls that have not returned, of this rodio player and of every
	/// other one on the output.
	inside: Arc<AtomicUsize>,
	/// Whether the pulls are copied into the tap.
	copy: Arc<AtomicBool>,
	tap: Arc<Tap>,
	/// The samples of the frame the output is partway through.
	frame: Vec<Sample>,
}

impl Pulled {
	// A pull that panicked poisoned the lock. The queue under it can still
	// be pulled and dropped.
	fn out(&self) -> MutexGuard<'_, SourcesQueueOutput> {
		self.out.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

impl Iterator for Pulled {
	type Item = Sample;

	fn next(&mut self) -> Option<Sample> {
		// A pull that panics never returns. The count drops with this all
		// the same, so the output isn't taken to wait on a pull for good.
		struct Inside<'a>(&'a AtomicUsize);
		impl Drop for Inside<'_> {
			fn drop(&mut self) {
				self.0.fetch_sub(1, Ordering::Relaxed);
			}
		}
		self.inside.fetch_add(1, Ordering::Relaxed);
		let _inside = Inside(&self.inside);
		let sample = self.out().next();
		let n = self.pulls.fetch_add(1, Ordering::Relaxed);
		match sample {
			Some(sample) if self.copy.load(Ordering::Relaxed) => {
				self.tap.keep(&mut self.frame, n, sample);
			}
			// A frame cut short is dropped, so none holds samples from two
			// times.
			_ => self.frame.clear(),
		}
		sample
	}

	fn size_hint(&self) -> (usize, Option<usize>) {
		self.out().size_hint()
	}
}

impl Source for Pulled {
	fn current_span_len(&self) -> Option<usize> {
		self.out().current_span_len()
	}

	fn channels(&self) -> ChannelCount {
		self.out().channels()
	}

	fn sample_rate(&self) -> SampleRate {
		self.out().sample_rate()
	}

	fn total_duration(&self) -> Option<Duration> {
		self.out().total_duration()
	}

	fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
		self.out().try_seek(pos)
	}
}

// A track's source on a rigged output. While the rig's slow switch is on, a
// pull of it waits and doesn't return, as a pull waits on a read of a file
// that hangs. The wait ends when the audio thread drops the rig. A pull of it
// panics when the rig says so.
fn slow(source: Decoder<BufReader<File>>, rig: Weak<Rig>) -> impl Source + Send + 'static {
	const CHECK: Duration = Duration::from_millis(10);
	source.periodic_access(CHECK, move |_| {
		if rig
			.upgrade()
			.is_some_and(|rig| rig.broken.swap(false, Ordering::Relaxed))
		{
			panic!("the rig broke this pull");
		}
		while rig
			.upgrade()
			.is_some_and(|rig| rig.slowed.load(Ordering::Relaxed))
		{
			thread::sleep(CHECK);
		}
	})
}

// An error ends with the file's name and leaves its folders out. The alert
// cuts its text at the right, so a narrow pane cuts the name and keeps the
// reason. The player opens nothing but a regular file. The open of a named
// pipe waits for a writer, and the audio thread would wait with it.
fn decode(path: &Path) -> Result<Decoder<BufReader<File>>, String> {
	let name = path.file_name().unwrap_or(path.as_os_str());
	let name = name.to_string_lossy();
	if fs::metadata(path).is_ok_and(|meta| !meta.is_file()) {
		return Err(format!("not a file: {name}"));
	}
	let file = File::open(path).map_err(|e| format!("{e}: {name}"))?;
	Decoder::try_from(file).map_err(|e| format!("{e}: {name}"))
}

/// How many sample events a wake at `now` owes when one was due at `due`,
/// and when the next is due. A late wake owes one for each deadline it
/// passed, and each takes its own frame's time from the tap. A wake over
/// `TICK` late owes one, and the deadline starts again from the clock. A
/// machine that slept would send thousands at once without that limit.
fn catch_up(due: Instant, now: Instant) -> (u32, Instant) {
	let late = now.saturating_duration_since(due);
	if late > TICK {
		return (1, now + FRAME);
	}
	let owed = (late.as_nanos() / FRAME.as_nanos()) as u32 + 1;
	(owed, due + FRAME * owed)
}

struct Audio<F> {
	/// A new one plays each start of a track and each seek. The audio
	/// crate's seek, and its append after a stop, wait for the thread that
	/// pulls the audio, and a stalled device never pulls. A new player
	/// needs neither call.
	rodio: rodio::Player,
	/// Dropping the device handle ends the sound, so it lives until the
	/// player gives the device up.
	sink: Option<MixerDeviceSink>,
	/// The rig of a rigged output, which the player gives up as it does a
	/// device. The threads that drain the audio end when it is dropped.
	rig: Option<Arc<Rig>>,
	notify: F,
	/// The sender each track's end callback gets a clone of.
	tx: Sender<Msg>,
	queue: Vec<PathBuf>,
	at: usize,
	state: State,
	/// In percent, so twenty steps down from full are exactly zero.
	volume: u8,
	/// How many rodio players have played a track. An end callback carries
	/// the count it was made at, so one from a player that is no longer the
	/// current one is ignored.
	started: u64,
	/// Where in the track the rodio player began. Its own position counts
	/// from there.
	base: Duration,
	/// The count of the output's pulls of the rodio player, what it was at
	/// the player's last tick, and how long the output has pulled nothing
	/// while the track played.
	pulls: Arc<AtomicUsize>,
	heard: Option<usize>,
	stuck: Duration,
	/// How many of the output's pulls have not returned, over every rodio
	/// player it still pulls.
	inside: Arc<AtomicUsize>,
	/// The queues of the earlier plays that the output may still hold.
	outs: Vec<Weak<Mutex<SourcesQueueOutput>>>,
	/// The device errors sent in the last `REPEAT`, and when each went out.
	told: Vec<(String, Instant)>,
	/// Whether the UI asked for the sample events.
	listening: bool,
	/// Whether the output copies its pulls. Every play's `Pulled` reads it.
	copy: Arc<AtomicBool>,
	/// The tap of the current play. There is none until a track has played.
	tap: Option<Arc<Tap>>,
	/// When a sample that isn't zero last came out of the tap, or when a
	/// `Load` cut off a track whose sample events were still due.
	sound: Option<Instant>,
	/// The part of a frame that the last sample event left over, in `FPS`ths
	/// of a frame. Not every rate is a whole number of frames to an event.
	part: u32,
}

impl<F: Fn(Event)> Audio<F> {
	fn emit(&self, event: Event) {
		(self.notify)(event);
	}

	fn pos(&self) -> Duration {
		self.base + self.rodio.get_pos()
	}

	fn run(&mut self, rx: &Receiver<Msg>) {
		// When the next position event is due. Only a playing track has a
		// position to report, so a paused or stopped player waits with no
		// timeout and does no work.
		let mut tick: Option<Instant> = None;
		// When the next sample event is due. It has its own deadline, because
		// `tick` counts a stall in steps of `TICK`. It runs on from the last
		// one and not from the clock, and a late wake sends every event it
		// missed, up to the limit in `catch_up`, so the rate holds.
		let mut frame: Option<Instant> = None;
		loop {
			self.gate();
			let msg = match [tick, frame].into_iter().flatten().min() {
				Some(due) => match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
					Ok(msg) => msg,
					Err(RecvTimeoutError::Timeout) => {
						let now = Instant::now();
						if tick.is_some_and(|due| due <= now) {
							self.tick();
							tick = (self.state == State::Playing).then(|| Instant::now() + TICK);
						}
						if let Some(due) = frame.filter(|due| *due <= now) {
							let (owed, next) = catch_up(due, now);
							for _ in 0..owed {
								self.frame(now);
							}
							frame = self.pace(frame, next, now);
						}
						continue;
					}
					Err(RecvTimeoutError::Disconnected) => return,
				},
				None => match rx.recv() {
					Ok(msg) => msg,
					Err(_) => return,
				},
			};
			match msg {
				Msg::Command(command) => self.obey(command),
				Msg::Ended(n) if n == self.started && self.state == State::Playing => self.ended(),
				Msg::Ended(_) => {}
				Msg::Device(kind, error) => self.fault(kind, error),
				Msg::Quit => return,
			}
			tick = (self.state == State::Playing)
				.then(|| tick.unwrap_or_else(|| Instant::now() + TICK));
			let now = Instant::now();
			frame = self.pace(frame, frame.unwrap_or(now + FRAME), now);
		}
	}

	/// When the next sample event is due: at `due` while `framed` holds, and
	/// never once it doesn't. `last` is the deadline before this one. A
	/// playing track always has one, so the events of a UI that still
	/// listens end only with a stop, the end of the queue, or the silence
	/// after a pause or a `Load`, and `Event::Quiet` marks that end.
	fn pace(&self, last: Option<Instant>, due: Instant, now: Instant) -> Option<Instant> {
		let next = self.framed(now).then_some(due);
		if last.is_some() && next.is_none() && self.listening {
			self.emit(Event::Quiet);
		}
		next
	}

	/// Lets the output copy its pulls while the UI listens and a track plays,
	/// and at no other time. A paused queue gives zeros. After a stop or a
	/// track's own end it gives the audio crate's filler, which has a rate
	/// and a channel count of its own. So `frame` makes the silence of a
	/// paused track, and an idle player copies nothing.
	fn gate(&self) {
		let copy = self.listening && self.state == State::Playing;
		self.copy.store(copy, Ordering::Relaxed);
	}

	/// Whether sample events are due: the UI listens, and a track plays or
	/// the last sound is under `QUIET` old. Past that a paused player has no
	/// deadline again. A stop forgets the last sound, so a stopped player
	/// has none at once. A `Load` counts as a sound, so the player it stops
	/// keeps its deadline for `QUIET` more.
	fn framed(&self, now: Instant) -> bool {
		let live = || self.sound.is_some_and(|at| now.duration_since(at) < QUIET);
		self.listening && self.tap.is_some() && (self.state == State::Playing || live())
	}

	/// Sends the next frame's time of what the output pulled. An output
	/// pulls in bursts, a sound device about three frames' time at once, so
	/// sending all the tap holds would leave most events empty and the
	/// picture standing still between bursts. A paused track gives one
	/// frame's time of silence once the tap is empty, and so does a track
	/// that a `Load` cut off. Nothing goes out when the last sound is `QUIET`
	/// old, though a playing track's samples are still taken, so its next
	/// sound is seen.
	fn frame(&mut self, now: Instant) {
		let Some(tap) = &self.tap else {
			return;
		};
		// The part of a frame left over is carried, so the events keep the
		// track's pace at any rate.
		self.part += tap.rate % FPS;
		let frames = tap.rate / FPS + self.part / FPS;
		self.part %= FPS;
		let mut samples = tap.take(frames as usize);
		if samples.is_empty() && self.state != State::Playing {
			samples = vec![0.0; (tap.rate / FPS) as usize * usize::from(tap.channels)];
		}
		if samples.iter().any(|sample| *sample != 0.0) {
			self.sound = Some(now);
		}
		if self.sound.is_some_and(|at| now.duration_since(at) < QUIET) {
			self.emit(Event::Samples {
				rate: tap.rate,
				channels: tap.channels,
				samples,
			});
		}
	}

	/// Sends the position of the playing track, and takes the device for
	/// stalled when the output has pulled no audio for `STALL`. A standing
	/// position doesn't show that. It also stands while a pull waits inside
	/// the track's source, on a read of a file that hangs. The output asked
	/// for that audio, so a slow source stalls nothing, however long it
	/// takes. That holds when the pull waits in a track the player has left.
	/// A device pulls every rodio player on one thread, so it can't pull the
	/// one made since until that pull returns. The time is counted in ticks
	/// and not on the clock, so a machine that slept and woke has stalled
	/// nothing. A new rodio player's first tick only notes the count.
	fn tick(&mut self) {
		self.emit(Event::Position(self.pos()));
		let waits = self.inside.load(Ordering::Relaxed) > 0;
		let pulls = self.pulls.load(Ordering::Relaxed);
		// A count that stands is an output that asked this rodio player for
		// nothing. A pull that has not returned, of any rodio player, is an
		// output that asked for audio and waits for it.
		self.stuck = if self.heard == Some(pulls) && !waits {
			self.stuck + TICK
		} else {
			Duration::ZERO
		};
		self.heard = Some(pulls);
		if self.stuck >= STALL && self.wired() {
			self.fall("stalled");
		}
	}

	/// Whether a device, real or rigged, takes the audio.
	fn wired(&self) -> bool {
		self.sink.is_some() || self.rig.is_some()
	}

	/// Gives up a sound device that is lost or stalled, and carries on with
	/// no sound in the state the player was in. It happens once. No device
	/// is left after it, so no later error or stall is a device's, and the
	/// sound comes back only when vibez starts again.
	fn fall(&mut self, why: &str) {
		let at = self.pos();
		// The user is told first, in case the drop of the device's handle
		// waits on the device.
		self.emit(Event::NoDevice);
		self.emit(Event::Error(format!("sound device: {why}, playing silent")));
		(self.sink, self.rig) = (None, None);
		// A stopped player has no track to carry on, and its next start
		// makes a rodio player of its own.
		if self.state != State::Stopped
			&& let Err(e) = self.cue(at)
		{
			self.halt();
			self.emit(Event::Error(e));
		}
	}

	/// Sorts an error of the open device by its kind. An error is sent once,
	/// and the same text again only after `REPEAT`, so a burst of one error
	/// is one alert.
	fn fault(&mut self, kind: CpalErrorKind, error: String) {
		// A device the player gave up can still have an error on its way.
		if !self.wired() {
			return;
		}
		match kind {
			CpalErrorKind::DeviceNotAvailable => self.fall("lost"),
			// The stream moved to the new default output and still runs.
			CpalErrorKind::DeviceChanged => {}
			// A stream that is no longer valid comes here too. Windows says
			// so when the default device changes and the old stream still
			// runs, so that kind is no loss by itself. A stream that did
			// die stops pulling, and the stall count finds it.
			_ => {
				let error = format!("sound device: {error}");
				let now = Instant::now();
				self.told.retain(|(_, at)| now.duration_since(*at) < REPEAT);
				if self.told.iter().all(|(told, _)| *told != error) {
					self.told.push((error.clone(), now));
					self.emit(Event::Error(error));
				}
			}
		}
	}

	fn obey(&mut self, command: Command) {
		match command {
			Command::Load(queue) => {
				// The UI sends a pick as a `Load` and then a `Jump`, and the
				// player can't see the `Jump` from here. So a `Load` doesn't
				// end the sample events as a stop does. It counts as the last
				// sound, and the events go on for the second a pause gets. A
				// track that starts in that second keeps them coming, with no
				// `Quiet` between.
				let now = Instant::now();
				let due = self.framed(now);
				self.halt();
				self.sound = due.then_some(now);
				self.queue = queue;
				self.at = 0;
				if !self.queue.is_empty() {
					self.emit(Event::Track(0));
				}
			}
			Command::Play => match self.state {
				State::Stopped => self.start(true),
				State::Paused => {
					self.rodio.play();
					self.set(State::Playing);
				}
				State::Playing => {}
			},
			Command::Pause if self.state == State::Playing => {
				self.rodio.pause();
				self.set(State::Paused);
				self.emit(Event::Position(self.pos()));
			}
			Command::Pause => {}
			Command::Stop => self.halt(),
			Command::Rewind | Command::Forward => self.seek(command == Command::Forward),
			Command::Next | Command::Previous => self.step(command == Command::Next),
			Command::Jump(to) => self.jump(to),
			Command::VolumeUp => self.turn(self.volume.saturating_add(VOLUME_STEP).min(100)),
			Command::VolumeDown => self.turn(self.volume.saturating_sub(VOLUME_STEP)),
			Command::Listen(on) => {
				// What the tap kept when the UI last stopped listening is
				// old by now.
				if on
					&& !self.listening
					&& let Some(tap) = &self.tap
				{
					tap.samples().clear();
				}
				self.listening = on;
			}
		}
	}

	fn set(&mut self, state: State) {
		if self.state != state {
			self.state = state;
			self.emit(Event::State(state));
		}
	}

	fn turn(&mut self, percent: u8) {
		self.volume = percent;
		let volume = f32::from(percent) / 100.0;
		self.rodio.set_volume(volume);
		self.emit(Event::Volume(volume));
	}

	/// Ends playback and goes back to the start of the current track. The
	/// last sound is forgotten, so no silence follows a stop as it follows a
	/// pause. That holds for a player a `Load` has stopped already, so a
	/// stop ends its silence too.
	fn halt(&mut self) {
		if self.state != State::Stopped {
			self.rodio.stop();
			self.set(State::Stopped);
			self.emit(Event::Position(Duration::ZERO));
		}
		self.sound = None;
	}

	/// Plays the current track from its start. A file that won't decode is
	/// skipped the way the player was going, and a skip that runs off an end
	/// of the queue stops the player. The errors go out last, after the
	/// events of the track the skip lands on.
	fn start(&mut self, forward: bool) {
		let from = self.at;
		let mut failed = vec![];
		let source = loop {
			let Some(path) = self.queue.get(self.at) else {
				return;
			};
			match decode(path) {
				Ok(source) => break Some(source),
				Err(e) => failed.push(e),
			}
			match self.beside(forward) {
				Some(to) => self.at = to,
				None => break None,
			}
		};
		if self.at != from {
			self.emit(Event::Track(self.at));
		}
		match source {
			Some(source) => {
				self.state = State::Playing;
				self.play(source, Duration::ZERO);
				self.emit(Event::State(State::Playing));
				self.emit(Event::Position(Duration::ZERO));
			}
			None => self.halt(),
		}
		for error in failed {
			self.emit(Event::Error(error));
		}
	}

	/// Frees the queue of each earlier play, with its track's source and the
	/// file that source holds open. An output drops a queue only when a pull
	/// finds it ended, so an output that pulls nothing would keep them all.
	/// The empty queue left in its place ends at the output's next pull. A
	/// pull that is inside a queue holds its lock, and the audio thread
	/// waits on no pull, so that queue stays until the next play.
	fn free(&mut self) {
		self.outs.retain(|out| {
			let Some(out) = out.upgrade() else {
				return false;
			};
			let mut out = match out.try_lock() {
				Ok(out) => out,
				Err(TryLockError::Poisoned(e)) => e.into_inner(),
				Err(TryLockError::WouldBlock) => return true,
			};
			*out = rodio::queue::queue(false).1;
			false
		});
	}

	/// Plays `source` on a new rodio player as the current track from `at`,
	/// paused when the player is. The player before it is dropped, which
	/// ends its sound, and the queues of the earlier plays are freed.
	fn play(&mut self, source: Decoder<BufReader<File>>, at: Duration) {
		self.free();
		let (rodio, out) = rodio::Player::new();
		let out = Arc::new(Mutex::new(out));
		self.outs.push(Arc::downgrade(&out));
		rodio.set_volume(f32::from(self.volume) / 100.0);
		if self.state == State::Paused {
			rodio.pause();
		}
		let tap = Arc::new(Tap::new(source.sample_rate(), source.channels()));
		let out = Pulled {
			out,
			pulls: Arc::default(),
			inside: self.inside.clone(),
			copy: self.copy.clone(),
			frame: Vec::with_capacity(tap.channels.into()),
			tap: tap.clone(),
		};
		(self.base, self.pulls, self.heard) = (at, out.pulls.clone(), None);
		// The gate is set before anything pulls the new rodio player, so a
		// track's first samples are copied too.
		self.tap = Some(tap);
		self.gate();
		self.started += 1;
		let (tx, n) = (self.tx.clone(), self.started);
		let rig = self.rig.as_ref().map(Arc::downgrade);
		match rig.clone() {
			Some(rig) => rodio.append(slow(source, rig)),
			None => rodio.append(source),
		}
		// The callback runs on the thread that pulls the audio, when the
		// track before it runs out. A stop doesn't run it.
		rodio.append(EmptyCallback::new(Box::new(move || {
			let _ = tx.send(Msg::Ended(n));
		})));
		// The track is queued before anything pulls the rodio player. The
		// device's mixer reads the channels and the rate when it takes the
		// player, and again only at the end of each span. An empty queue
		// would give it the wrong ones for the first span.
		match &self.sink {
			Some(sink) => sink.mixer().add(out),
			None => {
				thread::spawn(move || drain(out, rig));
			}
		}
		self.rodio = rodio;
	}

	/// Opens the current track again and plays it from `at`. The seek is
	/// made in the file before anything pulls it, so it waits on no output.
	/// On an error the track plays on as it was.
	fn cue(&mut self, at: Duration) -> Result<(), String> {
		// A player that isn't stopped has a current track.
		let Some(path) = self.queue.get(self.at) else {
			return Ok(());
		};
		let mut source = decode(path)?;
		source
			.try_seek(at)
			.map_err(|e| format!("can't seek: {e}"))?;
		// The audio crate holds a seek past the end at the track's length,
		// when it knows the length. The position is counted from there.
		let at = source.total_duration().map_or(at, |end| at.min(end));
		self.play(source, at);
		Ok(())
	}

	/// The current track ran out. The next one plays, and at the end of the
	/// queue the player stops.
	fn ended(&mut self) {
		if self.at + 1 < self.queue.len() {
			self.at += 1;
			self.emit(Event::Track(self.at));
			self.start(true);
		} else {
			self.halt();
		}
	}

	/// The place one step from the current one, when the queue has it.
	fn beside(&self, forward: bool) -> Option<usize> {
		let to = if forward {
			self.at.checked_add(1)
		} else {
			self.at.checked_sub(1)
		}?;
		(to < self.queue.len()).then_some(to)
	}

	fn step(&mut self, forward: bool) {
		let Some(to) = self.beside(forward) else {
			return;
		};
		let playing = self.state == State::Playing;
		if playing {
			self.rodio.stop();
		} else {
			self.halt();
		}
		self.at = to;
		self.emit(Event::Track(to));
		if playing {
			self.start(forward);
		}
	}

	/// The events are the track, the state, and the track's start, in that
	/// order, from any state. A paused or playing track is cut off with no
	/// stop event of its own.
	fn jump(&mut self, to: usize) {
		if to >= self.queue.len() {
			return;
		}
		if self.state != State::Stopped {
			self.rodio.stop();
		}
		self.at = to;
		self.emit(Event::Track(to));
		self.start(true);
	}

	// The audio crate seeks to an absolute position and holds a seek past
	// the end at the end, which ends the track. A stopped player has no
	// track to seek in.
	fn seek(&mut self, forward: bool) {
		if self.state == State::Stopped {
			return;
		}
		let pos = self.pos();
		let to = if forward {
			pos + SEEK_STEP
		} else {
			pos.saturating_sub(SEEK_STEP)
		};
		match self.cue(to) {
			Ok(()) => self.emit(Event::Position(self.base)),
			Err(e) => self.emit(Event::Error(e)),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn catch_up() {
		let due = Instant::now();
		// Two and a half frames late, the deadlines at `due`, one frame on,
		// and two frames on have passed.
		let late = due + FRAME * 5 / 2;
		assert_eq!(super::catch_up(due, late), (3, due + FRAME * 3));
		// Ten seconds is past the limit.
		let slept = due + Duration::from_secs(10);
		assert_eq!(super::catch_up(due, slept), (1, slept + FRAME));
	}
}
