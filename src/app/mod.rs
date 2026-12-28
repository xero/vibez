//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	collections::{HashMap, HashSet},
	fmt,
	path::{Path, PathBuf},
	sync::{
		Arc,
		mpsc::{self, Receiver, RecvTimeoutError, Sender},
	},
	thread,
	time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use ratatui::DefaultTerminal;

use crate::{
	art::{self, Pixels},
	config::{self, Keymap, Settings},
	model::{
		self, Track,
		playlist::{BadName, Fault, Store},
		tags::{self, Field, SaveError, Tags},
	},
	player::{self, Command, Output, State},
	screens::{Screen, View},
	shell::{self, Dir, Lookup, Mode, Shell, Split},
	synesthesia::Analyzer,
	term,
};

/// Everything the loop wakes for. One channel carries them all.
#[derive(Clone, Debug)]
pub enum Event {
	Key(KeyEvent),
	/// Text the terminal pasted, as it came. It is text for an open input and
	/// never a key, so no part of it is looked up in the keymap.
	Paste(String),
	/// The terminal changed size. The next draw reads the new size itself.
	Resize,
	Player(player::Event),
	/// The tag worker read one file.
	Tags(Track),
	/// The tag worker read the full tags of the track that was current when
	/// `app` asked. They are boxed because they are far larger than any
	/// other event.
	Sheet(Box<Tags>),
	/// The tag worker looked for the cover of the track at this path, the one
	/// that was current when `app` asked. There is no picture when the tags
	/// hold none, or hold one that won't decode.
	Cover(PathBuf, Option<Arc<Pixels>>),
	/// A reader panicked on the file at this path. It comes after the answer
	/// that stands in for the reader's.
	Unread(PathBuf),
	/// A signal asked vibez to end.
	Quit,
	/// The input thread stopped. The player holds a sender too, so the
	/// channel no longer closes when that thread does.
	Hangup,
}

/// What a key asks for. Only `App` applies one.
#[derive(Clone, Debug, PartialEq, Eq)]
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
	/// Step the screen the focused pane shows to the next style, or to the
	/// one before. Album art and Synesthesia each have a style.
	NextStyle,
	PrevStyle,
	/// Step the focused pane's Synesthesia to the next of its modes, or to
	/// the one before. Those are the pictures it draws, and none of them is
	/// one of the shell's four modes.
	NextVisual,
	PrevVisual,
	/// Turn the focused pane's goniometer the other way.
	Flip,
	Playback(Playback),
	/// A browser key, for the focused pane's playlist browser.
	Browse(Browse),
	/// A tag screen key, for the focused pane's tag screen.
	Tag(Tag),
	/// Save these values to this file's tags, and then put the file's new
	/// tags in the shared data. An empty value clears its field.
	Save(PathBuf, Vec<(Field, String)>),
	/// Make these paths the queue and play the one at this place in it.
	Play(Vec<PathBuf>, usize),
	/// Change a playlist, in its file first and then in the shared data.
	List(Edit),
	/// Read this playlist's file again. The browser asks when it opens the
	/// playlist's page.
	Refresh(String),
	/// Show this text in the alert, as an error.
	Alert(String),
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

/// What a browser key asks of the playlist browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browse {
	Up,
	Down,
	First,
	Last,
	PageUp,
	PageDown,
	/// Open the list, play the track, or pick the list.
	Open,
	/// Clear the find, or go back a page when there is none.
	Back,
	Find,
	New,
	Rename,
	/// Ask to delete the playlist, or remove the track.
	Delete,
	/// Open the page that picks the playlist a track goes to.
	Add,
	MoveDown,
	MoveUp,
}

/// What a tag screen key asks of the tag screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
	Up,
	Down,
	/// Open the field under the cursor for typing.
	Open,
	/// Save the unsaved edits to the file.
	Save,
	/// Drop the unsaved edits.
	Drop,
}

/// One change to a playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
	/// A new playlist that starts with these tracks. The last name is the
	/// playlist the browser showed them in. Tracks from the library have
	/// none, and neither does a list that starts empty.
	New(String, Vec<PathBuf>, Option<String>),
	/// One track of this playlist added, removed, or moved.
	Track(String, Change),
	/// From the first name to the second.
	Rename(String, String),
	Delete(String),
}

/// One change to a playlist's tracks. `App` makes it in the list as the file
/// holds it now, which can be newer than the list the browser showed. So a
/// change to a row carries the path the browser showed there, and it lands
/// only while the file's row still holds that path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
	/// Put this track at the end. The name is the playlist the browser showed
	/// it in, and a track from the library has none.
	Add(PathBuf, Option<String>),
	/// Take out the track at this row.
	Remove(usize, PathBuf),
	/// Trade the track at the first row with the one at the second.
	Move(usize, usize, PathBuf),
}

/// One playlist as the browser lists it. A file that can't be read keeps its
/// name, and holds the read's error, worded for the alert, in place of its
/// tracks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
	pub name: String,
	pub tracks: Result<Vec<PathBuf>, String>,
	/// A relative entry names no file, so `model` refuses a change to the
	/// tracks. The lock comes from the same read of the file as the tracks.
	pub locked: bool,
}

impl Playlist {
	fn read(store: &Store, name: String) -> Self {
		let (tracks, locked) = match store.load(&name) {
			Ok((tracks, locked)) => (Ok(tracks), locked),
			Err(e) => (Err(worded(&e)), false),
		};
		Self {
			name,
			tracks,
			locked,
		}
	}
}

/// The current track's cover, as far as the tag worker has answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Cover {
	/// The worker hasn't answered for this track yet, or no track is current.
	#[default]
	Waiting,
	/// The track's tags hold no picture, or one that won't decode.
	Missing,
	/// The picture, no larger than the worker keeps one. It is shared, so a
	/// pane holds the picture it drew with no copy of it.
	Found(Arc<Pixels>),
}

/// The data every screen reads and no screen changes. `App` fills it from
/// the player's events, the two folders, and the tag worker.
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
	/// The files under the `[library]` folder, when vibez has one.
	pub library: Option<Vec<PathBuf>>,
	/// The playlists, sorted by name.
	pub playlists: Vec<Playlist>,
	/// The tags the worker has read so far, by path.
	pub tags: HashMap<PathBuf, Track>,
	/// The current track's full tags. There are none until the worker has
	/// read them, and none with no current track.
	pub sheet: Option<Tags>,
	/// The current track's cover.
	pub cover: Cover,
	/// What Synesthesia draws from. It holds nothing until samples come, and
	/// nothing again once the player says the sound is over or no pane shows
	/// that screen.
	pub synesthesia: Analyzer,
}

// The longer side of a cover as the worker keeps it, in pixels. A cover can
// be thousands of pixels wide, and a pane samples the kept one again each
// time its size or its style changes.
const COVER: usize = 512;

/// The tag worker's answer for one track's cover: the picture `model` picks
/// from the file's tags, decoded and cut to the size the worker keeps. `run`
/// calls this on the worker's thread and never on the loop's, so a large
/// cover never holds a frame up. A test calls it to answer as the worker
/// does.
pub fn cover(path: &Path) -> Event {
	let decoded = model::picture(path).and_then(|bytes| art::decode(&bytes).ok());
	let kept = decoded.map(|pixels| Arc::new(pixels.shrink(COVER)));
	Event::Cover(path.into(), kept)
}

// The error the loop ends with when the input thread is gone.
const GONE: &str = "the input thread stopped";

// The reason the alert gives for a file whose reader panicked.
const UNREAD: &str = "can't read";

// A file's name as an alert shows it.
fn name(path: &Path) -> String {
	let name = path.file_name().unwrap_or(path.as_os_str());
	name.to_string_lossy().into_owned()
}

// The refusal of a track on its way into a list, when the playlist the
// browser showed it in no longer holds its path. It holds that playlist's
// name. It is a type of its own so that `apply` can tell this refusal from
// every other and read that playlist again.
#[derive(Debug)]
struct Lost(String);

impl fmt::Display for Lost {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "no longer holds this track: {}", self.0)
	}
}

impl std::error::Error for Lost {}

// A playlist error as the alert shows it. The alert is cut at the right, so
// an error that names something puts the reason first and the name last.
// `model` words the same error the other way round for the command line. A
// name no playlist can take is in quotes, so an empty one still shows.
fn worded(error: &anyhow::Error) -> String {
	if let Some(BadName { name, why, .. }) = error.downcast_ref() {
		return format!("{why}: {name:?}");
	}
	match error.downcast_ref() {
		Some(Fault { name, why, .. }) => format!("{why}: {name}"),
		None => format!("{error:#}"),
	}
}

// The system's reason without the ` (os error N)` that `io::Error` ends it
// with, whatever the number, and without the period Windows ends its own
// text with. A text with no such number stays as it is.
fn reason(why: &str) -> &str {
	let code = |n: &str| n.strip_suffix(')')?.parse::<i32>().ok();
	match why.rsplit_once(" (os error ") {
		Some((why, n)) if code(n).is_some() => why.strip_suffix('.').unwrap_or(why),
		_ => why,
	}
}

// A folder's error as the start-up alert shows it: the short reason, and
// then the folder with `home` at the front of its path shown as `~`. A home
// folder that is not absolute counts as none, as it does at the load.
fn short(error: &anyhow::Error, home: Option<&Path>) -> String {
	let Some(Fault { name, why, .. }) = error.downcast_ref() else {
		return worded(error);
	};
	let why = reason(why);
	let home = home.filter(|home| home.is_absolute());
	match home.and_then(|home| Path::new(name).strip_prefix(home).ok()) {
		// Joining an empty rest would leave a separator at the end.
		Some(rest) if rest.as_os_str().is_empty() => format!("{why}: ~"),
		Some(rest) => format!("{why}: {}", Path::new("~").join(rest).display()),
		None => format!("{why}: {name}"),
	}
}

// Whether two key codes are one key, with a letter in either case.
fn alike(a: KeyCode, b: KeyCode) -> bool {
	match (a, b) {
		(KeyCode::Char(a), KeyCode::Char(b)) => a.to_lowercase().eq(b.to_lowercase()),
		_ => a == b,
	}
}

// Whether an action changes the panes' layout or the screen a pane shows.
// It counts when it is refused too, as a split with no room for it is.
fn lays(action: &Action) -> bool {
	use Action::{Close, Move, NextScreen, PrevScreen, Resize, Split};
	matches!(
		action,
		Split(_) | Close | Move(_) | Resize(_) | NextScreen | PrevScreen
	)
}

// The track of a file whose reader panicked. Its file name is the title, as
// it is for a file the reader can't open. A reader panics only on a file it
// opened, so the track is not marked missing.
fn untitled(path: &Path) -> Track {
	Track {
		path: path.into(),
		title: name(path),
		..Track::default()
	}
}

/// One of the tag worker's three reads of a file. The loop makes the first
/// two as well, for a track that becomes current and after a save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
	/// The tags a row shows, and the length.
	Track,
	/// The full tags.
	Sheet,
	/// The cover.
	Cover,
}

impl Read {
	// Reads the file at `path` under the guard, and gives the events that
	// carry the answer. A reader that panics on the file costs that file its
	// answer and nothing more, and the events are then those of `lost`.
	fn events(self, path: &Path) -> Vec<Event> {
		let read = || match self {
			Self::Track => Event::Tags(Track::read(path)),
			Self::Sheet => Event::Sheet(Tags::read(path).into()),
			Self::Cover => cover(path),
		};
		term::guard(read).map_or_else(|| self.lost(path).into(), |event| vec![event])
	}

	/// The events for a file whose reader panicked: the answer the reader
	/// gives for a file it can't open, and then the report. The track has its
	/// file name as the title, and there is no cover. The full tags hold
	/// nothing but the reason the file can't be edited, which is the one a
	/// file has when its tags won't parse. A test calls this to answer as
	/// the worker does.
	pub fn lost(self, path: &Path) -> [Event; 2] {
		let path = path.to_path_buf();
		let answer = match self {
			Self::Track => Event::Tags(untitled(&path)),
			Self::Sheet => Event::Sheet(Box::new(Tags {
				path: path.clone(),
				locked: Some(tags::UNREADABLE.into()),
				..Tags::default()
			})),
			Self::Cover => Event::Cover(path.clone(), None),
		};
		[answer, Event::Unread(path)]
	}
}

/// Starts the player with `queue`, stopped on its first track, and runs the
/// TUI until the user quits. `library` is the files under the `[library]`
/// folder, which `model::pick` found, and `fault` is why the default one
/// can't be read, which `pick` gave too. Nothing here needs the main thread.
pub fn run(
	settings: Settings,
	queue: Vec<PathBuf>,
	library: Option<Vec<PathBuf>>,
	fault: Option<Fault>,
) -> Result<()> {
	// The panic hook goes in before any thread starts, so it covers the
	// player's threads and the tag worker from their first line.
	term::hook();
	let (tx, rx) = mpsc::channel();
	let mut app = App::new(settings);
	app.home = config::home();
	let listed = app.scan(library, fault, Instant::now());
	// The player comes first. Opening the sound device can print, and that
	// has to land before the terminal is taken.
	let events = tx.clone();
	let player = player::spawn(Output::Default, move |event| {
		let _ = events.send(Event::Player(event));
	});
	app.load(player, queue);
	// The lists' tags are read off the loop's thread, one file at a time, so
	// a long list never holds a frame up. The worker reads the lists as they
	// are at the start, and then each path `app` sends it, for as long as
	// `app` holds the sender.
	let (paths, later) = mpsc::channel();
	app.tag(paths);
	// The full tags are read for the current track alone, because that read
	// takes the whole file into memory. `app` names the track on a channel
	// of its own and then sends its path on the first one, which wakes the
	// worker. The worker looks here after each file it reads, so the full
	// read never waits behind a long list, and it reads only the last track
	// named. That track's cover is decoded here too, after its full tags, so
	// the tag screen never waits behind a decode.
	let (current, full) = mpsc::channel();
	app.sheet(current);
	let tags = tx.clone();
	thread::spawn(move || {
		// Each read runs under the guard, so a reader that panics on one
		// file ends neither the worker nor vibez. The worker sends what
		// stands in for that answer and reads on.
		let answer = |read: Read, path: &Path| {
			let mut events = read.events(path).into_iter();
			events.all(|event| tags.send(event).is_ok())
		};
		for path in listed.into_iter().chain(later) {
			if !answer(Read::Track, &path) {
				break;
			}
			if let Some(path) = full.try_iter().last()
				&& !(answer(Read::Sheet, &path) && answer(Read::Cover, &path))
			{
				break;
			}
		}
	});
	// From here SIGTERM and SIGINT quit through the loop. Until the device
	// is open they keep their default action, so ctrl-c still ends a start
	// that hangs.
	#[cfg(unix)]
	term::signals(tx.clone());
	let mut terminal = term::init().context("can't take the terminal")?;
	term::input(tx);
	let out = app.run(&mut terminal, &rx);
	term::restore(terminal);
	out
}

pub struct App {
	pub settings: Settings,
	pub shared: Shared,
	pub shell: Shell,
	keymap: Keymap,
	/// The home folder, which the start-up alert writes as `~`. There is
	/// none until `run` sets it, so no test gets the real one.
	pub home: Option<PathBuf>,
	/// The playlist folder. There is none until `scan`, and none after it
	/// when vibez has no home folder and no `[library] playlists` key.
	store: Option<Store>,
	/// The sender of the player's commands. There is none until `load`.
	player: Option<Sender<Command>>,
	/// The sender of the paths the tag worker reads. There is none until
	/// `tag`.
	worker: Option<Sender<PathBuf>>,
	/// The sender of the path whose full tags the tag worker reads. There is
	/// none until `sheet`.
	full: Option<Sender<PathBuf>>,
	/// What the player was last told: whether to send its samples.
	listening: bool,
	/// The files the alert has named as unreadable since the player last
	/// named a track. Up to four readers can fail on one file, and the alert
	/// shows for the first alone.
	unread: HashSet<PathBuf>,
	/// The key press the last turn kept for after the next frame. `kept`
	/// takes it.
	kept: Option<Event>,
	quit: bool,
}

impl App {
	pub fn new(settings: Settings) -> Self {
		Self {
			keymap: Keymap::new(&settings.keys.leader),
			settings,
			shared: Shared::default(),
			shell: Shell::default(),
			home: None,
			store: None,
			player: None,
			worker: None,
			full: None,
			listening: false,
			unread: HashSet::new(),
			kept: None,
			quit: false,
		}
	}

	/// Puts the library's files in the shared data, reads the playlist folder
	/// into it, and returns every path in the two once, for the tag worker.
	/// `run` calls this before the first frame. `new` reads no file. `fault`
	/// is why the default library folder can't be read, and the alert shows
	/// it. The alert holds one text, so when the playlist folder can't be
	/// read either, that folder's fault takes its place.
	pub fn scan(
		&mut self,
		library: Option<Vec<PathBuf>>,
		fault: Option<Fault>,
		now: Instant,
	) -> Vec<PathBuf> {
		let (ms, home) = (self.settings.alert.error_ms, self.home.as_deref());
		if let Some(fault) = fault {
			self.shell.flash(&short(&fault.into(), home), ms, now);
		}
		let shared = &mut self.shared;
		shared.library = library;
		// Every read of a playlist goes through this store, so each one looks
		// for a relative entry under the library folder too.
		let library = &self.settings.library;
		let store = |dir| Store::new(dir).library(library.path.as_deref());
		self.store = library.playlist_dir().map(store);
		if let Some(store) = &self.store {
			match store.names() {
				Ok(names) => {
					let read = |name| Playlist::read(store, name);
					shared.playlists = names.into_iter().map(read).collect();
				}
				Err(e) => self.shell.flash(&short(&e, home), ms, now),
			}
		}
		let lists = shared.playlists.iter().flat_map(|list| &list.tracks);
		let mut seen = HashSet::new();
		(shared.library.iter().chain(lists).flatten())
			.filter(|path| seen.insert(*path))
			.cloned()
			.collect()
	}

	/// Takes the player's command sender and hands the player its queue.
	pub fn load(&mut self, player: Sender<Command>, queue: Vec<PathBuf>) {
		self.player = Some(player);
		self.shared.queue = queue.clone();
		self.send(Command::Load(queue));
		// This player has heard no `Listen` yet.
		self.listening = false;
		self.listen();
	}

	/// Takes the sender of the paths the tag worker reads. A test holds the
	/// other end and reads what `app` sent.
	pub fn tag(&mut self, worker: Sender<PathBuf>) {
		self.worker = Some(worker);
	}

	/// Takes the sender of the path whose full tags the tag worker reads,
	/// which is the current track's. A test holds the other end and reads
	/// what `app` sent.
	pub fn sheet(&mut self, worker: Sender<PathBuf>) {
		self.full = Some(worker);
	}

	// A player that is gone has nobody to tell, so a failed send is dropped.
	fn send(&self, command: Command) {
		if let Some(player) = &self.player {
			let _ = player.send(command);
		}
	}

	// One read of a file on the loop's thread. Its events come in as the
	// worker's do.
	fn read(&mut self, read: Read, path: &Path, now: Instant) {
		for event in read.events(path) {
			self.update(event, now);
		}
	}

	fn alert(&mut self, text: &str, now: Instant) {
		self.shell.flash(text, self.settings.alert.error_ms, now);
	}

	// Tells the player whether any pane shows Synesthesia, and only when the
	// answer changes. The player sends its samples while one does. When the
	// last one leaves, what the analyzer made of the sound goes too, so a
	// pane that comes back later never draws a sound that is long over.
	fn listen(&mut self) {
		let mut shown = false;
		let panes = &mut self.shell.panes;
		panes.each_mut(|view, _| shown |= view.screen == Screen::Synesthesia);
		if shown != self.listening {
			self.listening = shown;
			self.send(Command::Listen(shown));
			if !shown {
				self.shared.synesthesia = Analyzer::default();
			}
		}
	}

	pub fn quit(&self) -> bool {
		self.quit
	}

	// The one loop. It alone changes state, and it alone asks for a draw.
	fn run(&mut self, terminal: &mut DefaultTerminal, events: &Receiver<Event>) -> Result<()> {
		while !self.quit {
			let now = Instant::now();
			term::draw(terminal, |frame| {
				shell::draw(&mut self.shell, &self.shared, &self.settings, frame, now)
			})?;
			// A key the last turn kept waited for the frame above, so it comes
			// before anything on the channel. With none, sleep until the frame
			// changes on its own. With nothing pending that is forever, so an
			// idle vibez does no work.
			let event = match (self.kept(), self.shell.deadline(&self.settings, now)) {
				(Some(event), _) => Some(event),
				(None, Some(at)) => {
					match events.recv_timeout(at.saturating_duration_since(Instant::now())) {
						Ok(event) => Some(event),
						Err(RecvTimeoutError::Timeout) => None,
						Err(RecvTimeoutError::Disconnected) => bail!(GONE),
					}
				}
				(None, None) => Some(events.recv().context(GONE)?),
			};
			if let Some(event) = event {
				self.turn(event, events)?;
			}
		}
		Ok(())
	}

	/// What the loop does with `event` between two frames. One frame covers
	/// every event that is waiting. The tag worker sends an event for each
	/// file in the lists, the player sends 60 sample events a second, and a
	/// held key sends a press for each repeat. So a key never waits behind a
	/// frame for each of them, and none of them can pile up when a frame takes
	/// longer than the time between two of them. A held key's waiting repeats
	/// act once. A press is dropped when its key, its modifiers, and the
	/// action it looks up to are those of the press before it and `merged`
	/// holds for it, whatever tags and sample events came between the two. A
	/// press that means something else acts. So on now playing the second
	/// `s` of `ctrl-w s s` is the screen's key and no repeat of the split. A
	/// release of the key pressed last ends the merge, so the press after it
	/// acts, and the release counts with any modifiers and with its letter
	/// in either case. Rewind, Forward, and a character typed into an open
	/// input keep every press, and the keys that edit the input merge. A
	/// screen can read a size that only a frame writes, as the browser's
	/// page step reads its list's height. So once an event of the turn
	/// changes the layout, the turn keeps the next press that `merged` holds
	/// for and that is no repeat. It takes no more, and that press starts
	/// the turn after the next frame. A terminal resize changes the layout,
	/// and so do a split, a close, a pane's move or resize, and a step of a
	/// pane's screen. `merged` holds for every key that reads such a size.
	/// A press it doesn't hold for acts at once, so Rewind, Forward, and a
	/// character typed into an open input keep every press here too, and a
	/// key with no action costs no frame while no input is open. Until a
	/// press is kept, every other event still acts in this turn, and a
	/// repeat that merges is still dropped. So a key held in resize mode is one step to a frame,
	/// and a window's drag is one frame, with a key held through it too
	/// when that key keeps one meaning. `kept` hands the kept press to the
	/// caller. Once an event quits vibez, the turn takes no more. A test
	/// calls this, because `run` takes the real terminal.
	pub fn turn(&mut self, event: Event, events: &Receiver<Event>) -> Result<()> {
		let (mut event, quit) = (Some(event), self.quit);
		// The press before this one: its key, its modifiers, and its action.
		let mut held = None::<(KeyCode, _, _)>;
		// Whether an event of this turn changed the layout, so the sizes the
		// last frame wrote are old.
		let mut stale = false;
		while let Some(next) = event {
			if matches!(next, Event::Hangup) {
				bail!(GONE);
			}
			// With no keyboard protocol on, a terminal marks no repeat, so a
			// repeat is a press of the same key with the same modifiers that
			// looks up to the same action.
			let key = match next {
				Event::Key(key) => Some(key),
				_ => None,
			};
			let kind = |kind| key.filter(|key| key.kind == kind);
			// Windows sends a release when a key comes up and none while it
			// is held, so the next press of that key is a new tap. Shift,
			// ctrl, and alt make no event of their own. When one of them
			// comes up before its key, the key's release holds no such
			// modifier, and a capital's release is the small letter. So a
			// release counts by its key alone, with a letter in either case.
			let up = kind(KeyEventKind::Release);
			if up.is_some_and(|up| held.iter().any(|(code, ..)| alike(*code, up.code))) {
				held = None;
			}
			let press = kind(KeyEventKind::Press);
			let now = press.map(|key| (key.code, key.modifiers, self.meant(key)));
			let same = now.is_some() && now == held;
			let merges = press.is_some_and(|key| self.merged(key));
			if !(same && merges) {
				// A press that never merges reads no size a frame writes,
				// so it acts now. Kept, a held Forward would take a frame
				// for each resize of a window's drag.
				if stale && merges {
					self.kept = Some(next);
					break;
				}
				let action = now.as_ref().and_then(|(.., action)| action.as_ref());
				stale |= matches!(next, Event::Resize) || action.is_some_and(lays);
				held = now.or(held);
				self.update(next, Instant::now());
			}
			event = (self.quit == quit)
				.then(|| events.try_recv().ok())
				.flatten();
		}
		Ok(())
	}

	/// Takes the press the last turn kept, when it kept one. `run` acts on it
	/// before it waits on the channel again, so the press waits for one frame
	/// and never for another event. A test calls this in `run`'s place.
	pub fn kept(&mut self) -> Option<Event> {
		self.kept.take()
	}

	// The action a press of `key` looks up to as things stand now, by the
	// rule of `Shell::lookup`, with the leader left as it is.
	fn meant(&self, key: KeyEvent) -> Option<Action> {
		let (shell, keymap) = (&self.shell, &self.keymap);
		let table = shell.table();
		keymap.get(table, key).or_else(|| {
			let view = shell.panes.focused()?;
			(table == Lookup::Mode(Mode::Normal) && !view.typing())
				.then(|| keymap.get(Lookup::Screen(view.screen), key))
				.flatten()
		})
	}

	// Whether a waiting press of `key` merges into the press before it, once
	// the two are the same key with the same modifiers and look up to the
	// same action. A key bound to an action merges. Rewind and Forward are
	// the two that don't, because holding one moves the playhead and every
	// press counts. A key with no row doesn't either, with one exception. In
	// normal mode it reaches the focused screen, and while that screen takes
	// typed text, a key that types a character is text, where two presses of
	// one key are two characters. A key that types none there edits the text
	// or ends it, as Backspace and Enter do, and it merges. The action is
	// part of the match because a key can change what it means from one
	// press to the next. The leader pressed twice does. Its first press
	// looks up to the leader, and its second has no row in the leader's
	// table, so neither repeats the press before it and each acts. An open
	// input then gets the key once for every two presses, however many wait.
	fn merged(&self, key: KeyEvent) -> bool {
		let (table, view) = (self.shell.table(), self.shell.panes.focused());
		let normal = table == Lookup::Mode(Mode::Normal);
		let scrub = |key| matches!(key, Playback::Rewind | Playback::Forward);
		match self.meant(key) {
			Some(action) => !matches!(action, Action::Playback(key) if scrub(key)),
			None => normal && view.is_some_and(|view| view.typing() && !view.types(key)),
		}
	}

	pub fn update(&mut self, event: Event, now: Instant) {
		let key = match event {
			Event::Key(key) => key,
			// A paste goes to the focused pane's screen, the way typed text
			// does, and only in normal mode. The screen changes only its own
			// open input, so there is no action to apply. The leader is a
			// lookup and no mode, and a paste is no key, so a leader that is
			// waiting for its key still waits.
			Event::Paste(text) => {
				if self.shell.mode() == Mode::Normal
					&& let Some(view) = self.shell.panes.focused_mut()
				{
					view.paste(&self.shared, &text);
				}
				return;
			}
			Event::Player(event) => return self.hear(event, now),
			Event::Tags(track) => {
				let shared = &mut self.shared;
				// The current track is a copy of the cached tags, so an answer
				// for it replaces the copy too. A file retagged while vibez runs
				// then shows its new tags in now playing as well as in its row.
				if let Some(current) = &mut shared.track
					&& current.path == track.path
				{
					*current = track.clone();
				}
				shared.tags.insert(track.path.clone(), track);
				return;
			}
			// The worker can answer after the player has moved on, so full
			// tags for a track that is no longer current are dropped.
			Event::Sheet(sheet) => {
				let shared = &mut self.shared;
				if shared.track.as_ref().is_some_and(|t| t.path == sheet.path) {
					shared.sheet = Some(*sheet);
				}
				return;
			}
			// A cover for a track that is no longer current is dropped too.
			Event::Cover(path, pixels) => {
				let shared = &mut self.shared;
				if shared.track.as_ref().is_some_and(|t| t.path == path) {
					shared.cover = pixels.map_or(Cover::Missing, Cover::Found);
				}
				return;
			}
			// The answer that stands in for the reader's came first, so only
			// the alert is left. The reason goes in front of the name, as it
			// does in a save's error, so a long name is cut and the reason
			// isn't. A file the alert has named since the last track started
			// isn't named again, however many of its readers fail.
			Event::Unread(path) => {
				let text = format!("{UNREAD}: {}", name(&path));
				if self.unread.insert(path) {
					self.alert(&text, now);
				}
				return;
			}
			Event::Quit => return self.apply(Action::Quit, now),
			Event::Resize | Event::Hangup => return,
		};
		// Windows reports a release for every press, so only presses act.
		if key.kind != KeyEventKind::Press {
			return;
		}
		let passes = self.shell.passes(&self.keymap, key);
		match self.shell.lookup(&self.keymap, key) {
			Some(action) => self.apply(action, now),
			// In normal mode a key with no binding belongs to the focused
			// pane's screen, and so does the leader pressed twice while
			// that screen takes typed text.
			None if passes => self.ask(now, |view, shared| view.key(shared, key)),
			None => {}
		}
	}

	// The one place the player's events change what the screens read. An
	// error changes none of it and goes to the alert.
	fn hear(&mut self, event: player::Event, now: Instant) {
		let shared = &mut self.shared;
		match event {
			// The tags come from the cache when the worker has read them. A
			// track the cache lacks is read here, when it becomes current, and
			// not with every file in the queue at the start. Either way the
			// worker reads the file again, because the cached tags can be older
			// than the file, and its answer replaces them. The worker reads the
			// full tags too. It is asked for them first, because it looks for
			// that path only once a path on its first channel wakes it. The
			// full tags of the track before this one go, and those of the same
			// track played again stay until the answer replaces them. The
			// cover goes and stays by the same rule. The worker decodes it
			// when it reads the full tags, so one request covers both. The
			// read here runs under the guard, as the worker's reads do, so a
			// reader that panics on the track costs it its tags and ends
			// nothing. Each start is a new play, the same track's included, so
			// a file that can't be read is reported again from here on.
			player::Event::Track(at) => {
				self.unread.clear();
				let path = shared.queue.get(at);
				if shared.track.as_ref().map(|track| &track.path) != path {
					shared.cover = Cover::Waiting;
				}
				shared.at = at;
				let mut unread = None;
				shared.track = shared.queue.get(at).map(|path| {
					let cached = shared.tags.get(path).cloned();
					let read = || term::guard(|| Track::read(path));
					cached.or_else(read).unwrap_or_else(|| {
						unread = Some(path.clone());
						untitled(path)
					})
				});
				let path = shared.queue.get(at);
				shared.sheet.take_if(|sheet| Some(&sheet.path) != path);
				if let (Some(full), Some(path)) = (&self.full, path) {
					let _ = full.send(path.clone());
				}
				if let (Some(worker), Some(path)) = (&self.worker, path) {
					let _ = worker.send(path.clone());
				}
				if let Some(path) = unread {
					self.update(Event::Unread(path), now);
				}
			}
			player::Event::State(state) => shared.state = state,
			player::Event::Position(at) => shared.position = at,
			player::Event::Volume(volume) => shared.volume = volume,
			player::Event::NoDevice => shared.silent = true,
			// Each event holds about a sixtieth of a second of sound, so each
			// makes a new picture. One that holds no samples changes nothing.
			// The analyzer leaves it, so an idle pane stays on its idle text
			// and a drawn one keeps its picture. The rate and the channel
			// count can change from one track to the next, and the analyzer
			// starts over at a new rate. A few events can still be on their
			// way when the last Synesthesia pane leaves, and those are
			// dropped, so the analyzer stays empty.
			player::Event::Samples {
				rate,
				channels,
				samples,
			} => {
				if self.listening {
					shared.synesthesia.feed(rate, channels, &samples);
				}
			}
			// The sound is over, because a track stopped, the queue ended,
			// or a paused track's bars have fallen. The analyzer goes back
			// to how it starts, so a Synesthesia pane shows its idle text
			// until the next samples come.
			player::Event::Quiet => shared.synesthesia = Analyzer::default(),
			player::Event::Error(error) => {
				self.shell.flash(&error, self.settings.alert.error_ms, now);
			}
		}
	}

	// Asks the focused pane's screen what it wants, and applies each answer.
	fn ask(&mut self, now: Instant, of: impl FnOnce(&mut View, &Shared) -> Vec<Action>) {
		let view = self.shell.panes.focused_mut();
		for action in view.map(|view| of(view, &self.shared)).unwrap_or_default() {
			self.apply(action, now);
		}
	}

	// Writes one change to the playlist folder and then makes the same change
	// in the shared data. A write that fails changes nothing. The answer is
	// whether the change landed. It doesn't when a playlist's file no longer
	// holds the track the change names. Nothing is written then, and the
	// shared data takes the list as the file has it.
	fn edit(&mut self, edit: Edit) -> Result<bool> {
		let store = self.store.as_ref();
		let store =
			store.context("no home folder for the playlists, so set [library] playlists")?;
		let (lists, tags) = (&mut self.shared.playlists, &self.shared.tags);
		// The file holds every path made absolute. The shared data takes a
		// written list back from its file, so the next change's path matches.
		let written = |name: &str, tracks| store.read(name).unwrap_or(tracks);
		// The worker read the lists as they were at the start, and it reads a
		// list's rows again at each open. A track that came into a list any
		// other way has no tags yet, so the worker gets its path.
		let late = |tracks: &[PathBuf]| {
			let Some(worker) = &self.worker else { return };
			let mut seen = HashSet::new();
			let lacking = tracks.iter().filter(|path| !tags.contains_key(*path));
			for path in lacking.filter(|path| seen.insert(*path)) {
				let _ = worker.send(path.clone());
			}
		};
		// A track on its way into a list names the playlist the browser showed
		// it in. `model` refuses it while that playlist is locked and no file
		// is at the track's path, so the dead path is written nowhere else.
		// A pick page keeps the path its row held, and the playlist can have
		// lost that path since, as it does when a relative entry's file turns
		// up under the library folder. A path with no file that its playlist
		// no longer holds is refused here.
		let lent = |from: &Option<String>, track: &Path| {
			let Some(from) = from else { return Ok(()) };
			store.lends(from, track)?;
			let held = track.is_file() || store.read(from)?.iter().any(|held| held == track);
			ensure!(held, Lost(from.clone()));
			Ok(())
		};
		let mut landed = true;
		match edit {
			Edit::New(name, tracks, from) => {
				tracks.iter().try_for_each(|track| lent(&from, track))?;
				store.create(&name, &tracks)?;
				let tracks = written(&name, tracks);
				late(&tracks);
				let tracks = Ok(tracks);
				// A playlist whose file went away outside vibez keeps its row,
				// and the new file has just taken that row's name. The row
				// goes, so the name has one. So does a row under another
				// spelling of the name, where the file system takes the two
				// for one file. `model` asks it, because a fold of the names
				// here would drop a live list's row where it tells them apart.
				lists.retain(|list| list.name != name && !store.same(&list.name, &name));
				// The file was just written, and a written list holds no
				// relative entry.
				lists.push(Playlist {
					name,
					tracks,
					locked: false,
				});
			}
			// The list is read again first. It can have changed outside vibez
			// since its last read, and a save of the list as it was read then
			// would drop that change. A locked list is refused here, before
			// anything is written.
			Edit::Track(name, change) => {
				let mut tracks = store.unlocked(&name)?;
				landed = match change {
					Change::Add(track, from) => {
						lent(&from, &track)?;
						tracks.push(track);
						true
					}
					Change::Remove(at, track) if tracks.get(at) == Some(&track) => {
						tracks.remove(at);
						true
					}
					Change::Move(from, to, track)
						if tracks.get(from) == Some(&track) && to < tracks.len() =>
					{
						tracks.swap(from, to);
						true
					}
					_ => false,
				};
				if landed {
					store.save(&name, &tracks)?;
					tracks = written(&name, tracks);
				}
				late(&tracks);
				if let Some(list) = lists.iter_mut().find(|list| list.name == name) {
					(list.tracks, list.locked) = (Ok(tracks), false);
				}
			}
			Edit::Rename(from, to) => {
				store.rename(&from, &to)?;
				// A row whose file went away outside vibez can still hold the
				// new name, or another spelling of it. It goes, as it does
				// when a new list takes its name. The renamed list's own row
				// stays, because a rename to another letter case of its name
				// leaves the old name a spelling of the new one.
				let stale = |name: &str| name == to || store.same(name, &to);
				lists.retain(|list| list.name == from || !stale(&list.name));
				if let Some(list) = lists.iter_mut().find(|list| list.name == from) {
					list.name = to;
				}
			}
			Edit::Delete(name) => {
				store.delete(&name)?;
				lists.retain(|list| list.name != name);
			}
		}
		lists.sort_by(|a, b| a.name.cmp(&b.name));
		Ok(landed)
	}

	// Reads one playlist again and puts what its file holds now in the shared
	// data, the lock with the tracks. A list that failed to read gets another
	// try here. The answer is the reason, when the read fails.
	fn refresh(&mut self, name: &str) -> Option<String> {
		let mut lists = self.shared.playlists.iter_mut();
		let list = lists.find(|list| list.name == name)?;
		*list = Playlist::read(self.store.as_ref()?, name.into());
		// The worker gets every row, whatever the cache holds, because the
		// cache can be older than the files. Its answer says whether a file
		// is there now and what its tags are now. A path the list holds
		// twice is sent once.
		if let (Some(worker), Ok(tracks)) = (&self.worker, &list.tracks) {
			let mut seen = HashSet::new();
			for path in tracks.iter().filter(|path| seen.insert(*path)) {
				let _ = worker.send(path.clone());
			}
		}
		list.tracks.as_ref().err().cloned()
	}

	fn apply(&mut self, action: Action, now: Instant) {
		let panes = &mut self.shell.panes;
		match action {
			Action::Quit => self.quit = true,
			Action::Leader => self.shell.lead(),
			Action::Mode(mode) => self.shell.set_mode(mode, &self.settings, now),
			// A split, a close, and a screen step each change the panes or
			// what one shows, so the player hears of each.
			Action::Split(how) => {
				panes.split(how, |from| View::new(from.screen));
				self.listen();
			}
			Action::Close => {
				panes.close();
				self.listen();
			}
			Action::Focus(dir) => panes.focus(dir),
			Action::Move(dir) => panes.swap(dir),
			Action::Resize(dir) => panes.resize(dir),
			Action::NextScreen | Action::PrevScreen => {
				if let Some(view) = panes.focused_mut() {
					view.screen = view.screen.step(action == Action::NextScreen);
				}
				self.listen();
			}
			// The alert names what the pane lands on, for as long as it names
			// one of the shell's modes. A screen with no style shows nothing.
			Action::NextStyle
			| Action::PrevStyle
			| Action::NextVisual
			| Action::PrevVisual
			| Action::Flip => {
				let cfg = &self.settings;
				let name = panes.focused_mut().and_then(|view| match action {
					Action::NextStyle | Action::PrevStyle => {
						let style = view.restyle(cfg, action == Action::NextStyle);
						style.map(art::Style::name)
					}
					Action::Flip => Some(view.flip(cfg).name()),
					_ => Some(view.remode(cfg, action == Action::NextVisual).name()),
				});
				if let Some(name) = name {
					self.shell.flash(name, cfg.alert.duration_ms, now);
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
			Action::Browse(key) => self.ask(now, |view, shared| view.browse(shared, key)),
			Action::Tag(key) => self.ask(now, |view, shared| view.tag(shared, key)),
			// The save runs here, on the loop's thread, as a playlist's write
			// does. It copies the whole file, so a large one holds the frame
			// for a moment. `model` leaves the file as it was when the save fails.
			Action::Save(path, edits) => match tags::save(&path, &edits) {
				// The file's new tags go into the shared data at once, the way
				// the worker's answers do, so now playing, the file's row in
				// the browser, and the tag screen show them with no wait. The
				// full tags are read only for the current track. The focused
				// pane asked for the save, so it is the one told. The worker can
				// still hold an answer it read before the save, and that answer
				// would put the old tags back. So the worker gets the path again
				// on each channel that took the new tags, and its fresh answer
				// follows the late one. The full-tag channel comes first, as it
				// does when a track becomes current. Both reads here run under
				// the guard, and a reader that panics is answered for and
				// reported as it is on the worker.
				Ok(()) => {
					self.read(Read::Track, &path, now);
					let current = self.shared.track.as_ref();
					if current.is_some_and(|track| track.path == path) {
						self.read(Read::Sheet, &path, now);
						if let Some(full) = &self.full {
							let _ = full.send(path.clone());
						}
					}
					if let Some(worker) = &self.worker {
						let _ = worker.send(path.clone());
					}
					if let Some(view) = self.shell.panes.focused_mut() {
						view.saved();
					}
				}
				// `model` says whether the error is the file's or one value's.
				// Its text can't, because a file can have a field's label as
				// its name. A file's error is the file's name and the reason.
				// The alert is cut at the right, where a long name would push
				// the reason off the frame, so the name goes after the reason
				// here. An error about one value starts with its field's label,
				// which is short and stays in front.
				Err(SaveError::File(name, why)) => self.alert(&format!("{why}: {name}"), now),
				Err(SaveError::Field(text)) => self.alert(&text, now),
			},
			// A find filter hides rows and never shrinks this list.
			Action::Play(queue, at) => {
				self.shared.queue = queue.clone();
				self.send(Command::Load(queue));
				self.send(Command::Jump(at));
			}
			Action::List(edit) => match self.edit(edit) {
				// Every pane's browser follows the change, and the one that
				// asked for it learns that it landed. A list that changed
				// outside vibez is followed too.
				Ok(landed) => {
					let shared = &self.shared;
					let follow = |view: &mut View, asked| view.changed(shared, asked && landed);
					self.shell.panes.each_mut(follow);
					if !landed {
						self.alert("the list changed outside vibez, so try that again", now);
					}
				}
				// An add is refused as lost when its pick page kept a path
				// that the track's playlist has lost since. That playlist is
				// read again, so its row holds the path its file gives now,
				// and every pane closes a pick page that kept a path the
				// playlist no longer holds, the pane that asked among them.
				// The next `a` on the row then names a path the playlist
				// holds. Any other error leaves the lists and the pages as
				// they are.
				Err(e) => {
					if let Some(Lost(from)) = e.downcast_ref() {
						self.refresh(from);
						let shared = &self.shared;
						let follow = |view: &mut View, _| view.lost(shared, from);
						self.shell.panes.each_mut(follow);
					}
					self.alert(&worded(&e), now);
				}
			},
			// Every pane's browser follows the read, as it follows a change.
			// A list that can't be read has no page, so the page the browser
			// just opened closes again, and the alert says why.
			Action::Refresh(name) => {
				let failed = self.refresh(&name);
				let shared = &self.shared;
				let follow = |view: &mut View, _| view.changed(shared, false);
				self.shell.panes.each_mut(follow);
				if let Some(why) = failed {
					self.alert(&why, now);
				}
			}
			Action::Alert(text) => self.alert(&text, now),
		}
	}
}

#[cfg(test)]
mod tests {
	// Windows ends its reason with a period and Unix doesn't. Both texts are
	// here so each runs on every system.
	#[test]
	fn reason() {
		let short = super::reason("Access is denied. (os error 5)");
		assert_eq!(short, "Access is denied");
		let short = super::reason("Permission denied (os error 13)");
		assert_eq!(short, "Permission denied");
	}
}
