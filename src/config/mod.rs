//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

mod keymap;

use std::{
	fmt, fs, io,
	num::NonZeroU32,
	path::{Path, PathBuf},
};

use etcetera::BaseStrategy;
use ratatui::style::Color;
use serde::{
	Deserialize, Deserializer,
	de::{Error as _, Unexpected},
};

pub use keymap::{Keymap, Leader};

use crate::{
	art::{Depth, Style},
	synesthesia::{Mode, Orientation},
};

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
	pub pane: Pane,
	pub border: Border,
	pub colors: Colors,
	pub alert: Alert,
	pub animation: Animation,
	pub library: Library,
	pub list: List,
	pub symbols: Symbols,
	pub art: Art,
	pub synesthesia: Synesthesia,
	pub keys: Keys,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pane {
	/// Blank cells between a pane's border and its content.
	pub padding: u16,
}

/// When a pane's border is drawn, and the glyph for each of its cells. A
/// glyph is a `char`, so the type refuses an empty one and a longer one at
/// load. Nothing checks how wide the character draws.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Border {
	/// Draw every pane's border in every mode. Without it only the focused
	/// pane has one, and only outside normal mode.
	pub always: bool,
	pub horizontal: char,
	pub vertical: char,
	/// What the animation puts in the focused pane's lines.
	pub horizontal_dash: char,
	pub vertical_dash: char,
	pub top_left: char,
	pub top_right: char,
	pub bottom_left: char,
	pub bottom_right: char,
	/// A tee is named for the frame edge it sits on, so `tee_top` has no
	/// line going up.
	pub tee_top: char,
	pub tee_bottom: char,
	pub tee_left: char,
	pub tee_right: char,
	pub cross: char,
}

impl Default for Border {
	fn default() -> Self {
		Self {
			always: false,
			horizontal: '─',
			vertical: '│',
			horizontal_dash: '┄',
			vertical_dash: '┆',
			top_left: '┌',
			top_right: '┐',
			bottom_left: '└',
			bottom_right: '┘',
			tee_top: '┬',
			tee_bottom: '┴',
			tee_left: '├',
			tee_right: '┤',
			cross: '┼',
		}
	}
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
	pub border: Color,
	pub border_focus: Color,
	pub alert_fg: Color,
	pub alert_bg: Color,
	/// The artist and the title on the now-playing screen.
	pub artist: Color,
	pub title: Color,
	/// An unselected row's bar in the playlist browser and on the tag screen,
	/// the marker on a list's row, the separator before a subtitle, and the
	/// scrollbar's track.
	pub list_bar: Color,
	pub list_bar_selected: Color,
	pub list_selected_bg: Color,
	/// Unselected text, subtitles, and the scrollbar's thumb.
	pub list_muted: Color,
	/// The marker on the current track's row while a track plays, and the
	/// marker after a tag field's unsaved value.
	pub list_accent: Color,
	/// A track whose file is missing. Unselected text is `list_muted`, so
	/// this has to be dimmer than that to show.
	pub list_missing: Color,
}

impl Default for Colors {
	fn default() -> Self {
		Self {
			border: Color::Reset,
			border_focus: Color::Cyan,
			alert_fg: Color::Black,
			alert_bg: Color::Cyan,
			artist: Color::Reset,
			title: Color::Reset,
			list_bar: Color::DarkGray,
			list_bar_selected: Color::Cyan,
			list_selected_bg: Color::Reset,
			list_muted: Color::Gray,
			list_accent: Color::Cyan,
			list_missing: Color::DarkGray,
		}
	}
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Alert {
	pub duration_ms: u32,
	/// Flash the alert on the way back to normal mode too.
	pub show_normal: bool,
	/// How long an error or a refusal shows: a player error, a playlist, the
	/// playlist folder, or the default library folder that can't be read, a
	/// playlist change or a tag save that fails, a key the playlist browser
	/// or the tag screen refuses, and a tag value its field can't hold. Zero
	/// shows none.
	pub error_ms: u32,
}

impl Default for Alert {
	fn default() -> Self {
		Self {
			duration_ms: 1000,
			show_normal: false,
			error_ms: 3000,
		}
	}
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Animation {
	pub enabled: bool,
	// A zero interval has no next step, so the type refuses it at load.
	pub interval_ms: NonZeroU32,
}

impl Default for Animation {
	fn default() -> Self {
		Self {
			enabled: true,
			interval_ms: NonZeroU32::new(100).unwrap(),
		}
	}
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Library {
	/// The folder searched for tracks when the command line names none. A
	/// playlist's relative entry with no file beside the playlist is looked
	/// for here too. It is unset by default, and `settle` fills an unset one
	/// with the home folder's `Music` when that is a folder.
	pub path: Option<PathBuf>,
	/// The folder that holds the playlists, when it isn't the default one.
	pub playlists: Option<PathBuf>,
	/// `settle` filled `path` in, so the settings file never named it. A
	/// default that can't be read starts vibez with no library, and a
	/// written path that can't is an error. No key sets this.
	#[serde(skip)]
	pub defaulted: bool,
}

impl Library {
	/// The folder that holds the playlists: `playlists` when it is set, or else
	/// `vibez/playlists` in the base strategy's data folder. That folder is
	/// `$XDG_DATA_HOME`, falling back to `~/.local/share`, on macOS and
	/// Linux. On Windows it is `%APPDATA%`, so the playlists sit beside the
	/// settings file. No home directory means no default folder.
	pub fn playlist_dir(&self) -> Option<PathBuf> {
		self.playlists.clone().or_else(|| {
			let dirs = etcetera::choose_base_strategy().ok()?;
			Some(dirs.data_dir().join("vibez").join("playlists"))
		})
	}
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct List {
	/// Rows kept between the cursor and an edge of a list.
	pub scrolloff: u16,
}

impl Default for List {
	fn default() -> Self {
		Self { scrolloff: 3 }
	}
}

/// The media glyphs, the two markers, and the list glyphs. The media glyphs
/// and the markers default to plain ASCII, so every terminal draws each
/// character one cell wide. The list glyphs don't.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Symbols {
	pub previous: String,
	pub rewind: String,
	pub play: String,
	pub pause: String,
	pub stop: String,
	pub forward: String,
	pub next: String,
	/// The playhead, and one cell of the line it moves along.
	pub head: String,
	pub track: String,
	/// What line 1 of now playing starts with when there is no sound
	/// device. An empty marker draws nothing.
	pub silent: String,
	/// A list row's left bar.
	pub bar: String,
	/// The markers on a list's row and on the current track's row.
	pub list: String,
	pub playing: String,
	pub scroll_track: String,
	pub scroll_thumb: String,
	/// The end of a text that was cut to fit.
	pub ellipsis: String,
	/// Sits before a subtitle, and in the header of the top page.
	pub separator: String,
	/// Starts the header of an open list.
	pub back: String,
	/// The cursor in a text that is being typed.
	pub cursor: String,
	/// What follows the value of a tag field whose edit isn't saved. An empty
	/// marker draws nothing.
	pub unsaved: String,
}

impl Default for Symbols {
	fn default() -> Self {
		let [
			previous,
			rewind,
			play,
			pause,
			stop,
			forward,
			next,
			head,
			track,
		] = ["|<", "<<", ">", "||", "[]", ">>", ">|", "|", "-"].map(String::from);
		Self {
			previous,
			rewind,
			play,
			pause,
			stop,
			forward,
			next,
			head,
			track,
			silent: "[no sound]".into(),
			bar: "┃".into(),
			list: "▶".into(),
			playing: "●".into(),
			scroll_track: "▏".into(),
			scroll_thumb: "▎".into(),
			ellipsis: "…".into(),
			separator: "·".into(),
			back: "‹".into(),
			cursor: "▏".into(),
			unsaved: "*".into(),
		}
	}
}

/// How the album art screen draws a cover.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Art {
	/// The style a pane starts in.
	pub style: Style,
	/// A cell's width over its height. vibez doesn't ask the terminal for
	/// it, and a cover drawn on a wrong one comes out stretched.
	#[serde(deserialize_with = "aspect")]
	pub cell_aspect: f64,
	pub colors: Depth,
}

impl Default for Art {
	fn default() -> Self {
		Self {
			style: Style::default(),
			cell_aspect: 0.5,
			colors: Depth::default(),
		}
	}
}

// A cover has no size on a cell of no width, of a negative one, or of one
// that is no number, so the load refuses each. TOML can write `inf` and `nan`.
fn aspect<'de, D: Deserializer<'de>>(from: D) -> Result<f64, D::Error> {
	let aspect = f64::deserialize(from)?;
	if aspect.is_finite() && aspect > 0.0 {
		Ok(aspect)
	} else {
		let got = Unexpected::Float(aspect);
		Err(D::Error::invalid_value(got, &"a finite number above zero"))
	}
}

/// How the Synesthesia screen draws the sound. It takes a cell's shape and
/// the color depth from `[art]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Synesthesia {
	/// The mode a pane starts in.
	pub mode: Mode,
	/// The style a pane starts in.
	pub style: Style,
	/// Which way a pane's goniometer stands at first.
	pub goniometer: Orientation,
	/// The colors of every mode, from quiet to loud, each as red, green,
	/// and blue.
	#[serde(deserialize_with = "gradient")]
	pub gradient: Vec<[u8; 3]>,
}

impl Default for Synesthesia {
	fn default() -> Self {
		Self {
			mode: Mode::default(),
			style: Style::Braille,
			goniometer: Orientation::default(),
			// The five stops of sawari-vis's tokyo-night theme.
			gradient: vec![
				[0x3d, 0x59, 0xa1],
				[0x7a, 0xa2, 0xf7],
				[0x7d, 0xcf, 0xff],
				[0xbb, 0x9a, 0xf7],
				[0xf7, 0x76, 0x8e],
			],
		}
	}
}

// A gradient runs from one color to another, so it holds at least two. Each
// is a `#` and six hex digits, and the load refuses any other form, a color's
// name included.
fn gradient<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<[u8; 3]>, D::Error> {
	let stop = |text: &String| {
		let hex = text.strip_prefix('#').filter(|hex| hex.len() == 6);
		// A sign is no digit, and the parse alone would take one.
		let hex = hex.filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()));
		let [_, r, g, b] = u32::from_str_radix(hex?, 16).ok()?.to_be_bytes();
		Some([r, g, b])
	};
	let texts = Vec::<String>::deserialize(from)?;
	if texts.len() < 2 {
		return Err(D::Error::invalid_length(texts.len(), &"two colors or more"));
	}
	let stops = texts.iter().map(|text| {
		let got = Unexpected::Str(text);
		stop(text).ok_or_else(|| D::Error::invalid_value(got, &"a color such as \"#7aa2f7\""))
	});
	stops.collect()
}

/// The one key a setting picks. Every other key is hardcoded.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Keys {
	/// The key every command that isn't a screen's own starts with, spelled
	/// the way tmux spells a key. One that a keymap table already binds is
	/// an error at load.
	pub leader: Leader,
}

/// A settings file that can't be used. It prints as the file's path and
/// then the cause.
#[derive(Debug)]
pub struct Error {
	path: PathBuf,
	cause: Cause,
}

#[derive(Debug)]
enum Cause {
	Read(io::Error),
	Parse(toml::de::Error),
}

impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "{}: ", self.path.display())?;
		match &self.cause {
			Cause::Read(e) => e.fmt(f),
			// The toml text ends in a newline, and the caller adds its own.
			Cause::Parse(e) => f.write_str(e.to_string().trim_end()),
		}
	}
}

impl std::error::Error for Error {}

// AGENTS.md, Architecture Constraints, Config path. The base strategy is XDG
// on macOS and Linux and %APPDATA% on Windows. No home directory means no
// default file.
fn default_path() -> Option<PathBuf> {
	let dirs = etcetera::choose_base_strategy().ok()?;
	Some(dirs.config_dir().join("vibez").join("settings.toml"))
}

/// Reads one settings file. A file that isn't there is an error when
/// `required`, and the defaults when not.
pub fn read(path: &Path, required: bool) -> Result<Settings, Error> {
	let fail = |cause| Error {
		path: path.to_path_buf(),
		cause,
	};
	match fs::read_to_string(path) {
		Ok(src) => toml::from_str(&src).map_err(|e| fail(Cause::Parse(e))),
		Err(e) if !required && e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
		Err(e) => Err(fail(Cause::Read(e))),
	}
}

// A path whose first component is exactly `~` gets `home` in its place. The
// match goes by component, so `~name` and a `~` further along stay as
// written, and `~\x` expands on Windows alone, where `\` separates
// components. A home folder that is not absolute counts as none, because
// `~/Music` joined to a relative one would land under the working folder.
fn expand(path: &Path, home: Option<&Path>) -> PathBuf {
	let home = home.filter(|home| home.is_absolute());
	match path.strip_prefix("~").ok().zip(home) {
		// Joining an empty rest would leave a separator at the end.
		Some((rest, home)) if rest.as_os_str().is_empty() => home.into(),
		Some((rest, home)) => home.join(rest),
		None => path.into(),
	}
}

/// Settles the two `[library]` paths against `home`, the home folder. A
/// leading `~` in either one becomes `home`. An unset `path` becomes `Music`
/// in `home` when that is a folder, and stays unset when it isn't, so a
/// missing `Music` folder is no error. A `path` filled in here is marked as
/// the default, and nothing here checks that the folder can be read. With no
/// `home`, or one that is not an absolute path, a `~` stays as written and
/// `path` gets no default.
///
/// `load` passes the real home folder. A test passes one of its own, so it
/// never reads the home folder of whoever runs it.
pub fn settle(mut settings: Settings, home: Option<&Path>) -> Settings {
	let library = &mut settings.library;
	let paths = [&mut library.path, &mut library.playlists];
	for path in paths.into_iter().flatten() {
		*path = expand(path, home);
	}
	if library.path.is_none() {
		let home = home.filter(|home| home.is_absolute());
		let music = home.map(|home| home.join("Music"));
		library.path = music.filter(|music| music.is_dir());
		library.defaulted = library.path.is_some();
	}
	settings
}

/// The home folder, when there is one. `load` settles the paths against it,
/// and `app::run` hands it to the app, whose start-up alert writes it as `~`.
pub fn home() -> Option<PathBuf> {
	let dirs = etcetera::choose_base_strategy().ok()?;
	Some(dirs.home_dir().into())
}

/// Loads the file `--config` names, or the default file when it names none.
/// Only the default file may be missing. A leading `~` in the file `--config`
/// names becomes the home folder, and `settle` runs on the loaded settings.
/// Nothing else looks up the home folder for a `~` or for the default
/// library, so `read` and `settle` never touch the real one.
pub fn load(flag: Option<&Path>) -> Result<Settings, Error> {
	let home = home();
	let home = home.as_deref();
	let settings = match flag {
		Some(path) => read(&expand(path, home), true),
		None => default_path().map_or_else(|| Ok(Settings::default()), |p| read(&p, false)),
	}?;
	Ok(settle(settings, home))
}
