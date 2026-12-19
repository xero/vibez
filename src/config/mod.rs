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
use serde::Deserialize;

pub use keymap::Keymap;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
	pub pane: Pane,
	pub colors: Colors,
	pub alert: Alert,
	pub animation: Animation,
	pub library: Library,
	pub symbols: Symbols,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pane {
	/// Blank cells between a pane's border and its content.
	pub padding: u16,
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
		}
	}
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Alert {
	pub duration_ms: u32,
	/// Flash the alert on the way back to normal mode too.
	pub show_normal: bool,
	/// How long a player error shows. Zero shows none.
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
	/// The folder searched for tracks when the command line names none.
	pub path: Option<PathBuf>,
}

/// The media glyphs and the marker. The defaults are plain ASCII, so every
/// terminal draws each character one cell wide.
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
		}
	}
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

/// Loads the file `--config` names, or the default file when it names none.
/// Only the default file may be missing.
pub fn load(flag: Option<&Path>) -> Result<Settings, Error> {
	match flag {
		Some(path) => read(path, true),
		None => default_path().map_or_else(|| Ok(Settings::default()), |p| read(&p, false)),
	}
}
