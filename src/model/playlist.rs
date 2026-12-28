//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	fmt, fs, io,
	path::{self, Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

/// The extension of the playlists vibez keeps.
const EXTENSION: &str = "m3u8";

// Microsoft, "Naming Files, Paths, and Namespaces", Naming Conventions. The
// device names Windows reserves in every folder, compared without case.
const RESERVED: [&str; 28] = [
	"CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
	"COM9", "COM¹", "COM²", "COM³", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
	"LPT9", "LPT¹", "LPT²", "LPT³",
];

/// Why a locked playlist is refused. On the command line the text follows
/// the playlist's name, or the file's name when the playlist is a PATH. In
/// the TUI the playlist's name follows the text.
pub const LOCKED: &str = "locked, a relative entry names no file";

/// An error about one playlist, music file, or folder. It keeps what it names
/// apart from the reason, because the two places that show it order them
/// differently. Its text is `<path>: <reason>`, the order the command line
/// prints. The TUI's alert is cut at the right, so `app` puts the reason
/// first and `name` last.
#[derive(Debug)]
pub struct Fault {
	// What the text names: the path, or a locked playlist's name.
	path: String,
	/// What the TUI names: a playlist by its name, a music file by its file
	/// name, and a folder by its whole path.
	pub name: String,
	pub why: String,
}

impl Fault {
	// A fault of the playlist `name`, whose file is `file`.
	fn list(file: &Path, name: &str, why: impl fmt::Display) -> Self {
		Self {
			path: file.display().to_string(),
			name: name.into(),
			why: why.to_string(),
		}
	}

	// A fault of the music file at `path`.
	fn track(path: &Path, why: impl fmt::Display) -> Self {
		let name = path.file_name().unwrap_or(path.as_os_str());
		Self {
			path: path.display().to_string(),
			name: name.to_string_lossy().into_owned(),
			why: why.to_string(),
		}
	}

	// A fault of the folder `dir`.
	pub(super) fn folder(dir: &Path, why: impl fmt::Display) -> Self {
		let dir = dir.display().to_string();
		Self {
			path: dir.clone(),
			name: dir,
			why: why.to_string(),
		}
	}

	// A locked playlist is named the same in both places.
	fn locked(name: &str) -> Self {
		Self {
			path: name.into(),
			name: name.into(),
			why: LOCKED.into(),
		}
	}
}

impl fmt::Display for Fault {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "{}: {}", self.path, self.why)
	}
}

impl std::error::Error for Fault {}

/// A name a playlist can't take, because no playlist can have it or because
/// one already does. Like `Fault`, it keeps the name apart from the reason.
/// Its text is the command line's, which has the name in quotes ahead of
/// `why`. The TUI's alert is cut at the right, so `app` puts `why` first and
/// the quoted name last.
#[derive(Debug)]
pub struct BadName {
	pub name: String,
	pub why: &'static str,
	// The words the text has ahead of the name.
	lead: &'static str,
}

impl BadName {
	// No playlist can have the name.
	fn refused(name: &str) -> Self {
		Self {
			name: name.into(),
			why: "can't be a playlist's name",
			lead: "",
		}
	}

	// A playlist has the name already.
	fn taken(name: &str) -> Self {
		Self {
			name: name.into(),
			why: "already exists",
			lead: "a playlist named ",
		}
	}
}

impl fmt::Display for BadName {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "{}{:?} {}", self.lead, self.name, self.why)
	}
}

impl std::error::Error for BadName {}

/// A playlist file is a PATH that ends in `.m3u8` or `.m3u`, in any letter
/// case.
pub fn is_file(path: &Path) -> bool {
	path.extension()
		.and_then(|ext| ext.to_str())
		.is_some_and(|ext| ext.eq_ignore_ascii_case(EXTENSION) || ext.eq_ignore_ascii_case("m3u"))
}

/// The entries of a playlist file, in the file's order. Two rules come from
/// RFC 8216 (HTTP Live Streaming) §4.1, Definition of a Playlist, the
/// nearest published text: the file is UTF-8, and a relative entry is
/// relative to the playlist. That text forbids a byte order mark, and here a
/// leading one is dropped. Blank lines and lines that start with `#` are
/// skipped.
pub fn read(file: &Path) -> Result<Vec<PathBuf>> {
	let loaded = load(file, None).with_context(|| file.display().to_string())?;
	Ok(loaded.0)
}

// The entries as `read` gives them, and whether the list is locked. Here the
// reading departs from RFC 8216 §4.1. A relative entry with no file beside
// the playlist is looked for under `library`, the way mpd reads its lists
// against its music folder. One found nowhere keeps its path beside the
// playlist and locks the list, because a save would write that path out as
// an absolute one that names nothing. An absolute entry is never looked
// for, so a dead one locks nothing. The error is the read's own and names
// nothing, because each caller names the file its own way.
pub(super) fn load(file: &Path, library: Option<&Path>) -> io::Result<(Vec<PathBuf>, bool)> {
	let text = fs::read_to_string(file)?;
	// A link's entries are relative to the file the link names, which is the
	// file a save replaces. Only a link is resolved, because `canonicalize`
	// gives a `\\?\` path on Windows, and a plain file's entries have to come
	// back under the path the caller gave.
	let real = fs::read_link(file).and_then(|_| fs::canonicalize(file));
	let dir = real.as_deref().unwrap_or(file).parent();
	let dir = dir.unwrap_or(Path::new(""));
	// The folder search makes the library folder absolute, so the same is done
	// here, and a file has one path wherever it is listed.
	let library = library.and_then(|dir| path::absolute(dir).ok());
	let mut locked = false;
	let entries = text
		.strip_prefix('\u{feff}')
		.unwrap_or(&text)
		.lines()
		.filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
		.map(|line| {
			let beside = dir.join(line);
			if Path::new(line).is_absolute() || beside.is_file() {
				return beside;
			}
			let found = library.as_ref().map(|dir| dir.join(line));
			found.filter(|path| path.is_file()).unwrap_or_else(|| {
				locked = true;
				beside
			})
		})
		.collect();
	Ok((entries, locked))
}

// The plain form mpd and cmus write: one absolute path to a line, `\n` line
// ends, and no `#EXTM3U` or `#EXTINF` line. The text goes to a new file that
// is renamed over the old one, so a failed write leaves the old list as it
// was. The first write makes the folder. A playlist that is a link is written
// through it, so the new file replaces the one the link names. `name` is the
// playlist's name, for a fault of the file itself.
fn write(file: &Path, name: &str, entries: &[PathBuf]) -> Result<()> {
	let mut text = String::new();
	for entry in entries {
		let full = path::absolute(entry).map_err(|e| Fault::track(entry, e))?;
		// A path that isn't Unicode, or one that holds a line end, can't be
		// read back as the path it was.
		match full.to_str() {
			Some(line) if !line.contains(['\n', '\r']) => {
				text += line;
				text.push('\n');
			}
			_ => return Err(Fault::track(&full, "a playlist can't hold this path").into()),
		}
	}
	let real = fs::canonicalize(file).unwrap_or_else(|_| file.into());
	let tmp = real.with_extension(format!("{EXTENSION}.tmp"));
	file.parent()
		.map_or(Ok(()), fs::create_dir_all)
		.and_then(|()| fs::write(&tmp, text))
		.and_then(|()| fs::rename(&tmp, &real))
		.inspect_err(|_| {
			let _ = fs::remove_file(&tmp);
		})
		.map_err(|e| Fault::list(file, name, e).into())
}

// The name is the file's name without its extension, so it has to be a file
// name on macOS, Linux, and Windows. The Windows rules are the strictest, and
// they are in Microsoft's "Naming Files, Paths, and Namespaces", Naming
// Conventions. A reserved name stays reserved with an extension after it. A
// leading period is refused too, which keeps `..` and hidden files out.
fn check(name: &str) -> Result<()> {
	let stem = name.split('.').next().unwrap_or(name);
	let refused = name.is_empty()
		|| name.starts_with('.')
		|| name.ends_with(['.', ' '])
		|| name.contains(|c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c))
		|| RESERVED.iter().any(|r| stem.eq_ignore_ascii_case(r));
	ensure!(!refused, BadName::refused(name));
	Ok(())
}

// Whether two names are one entry of their folder, which they are when the
// file system ignores what tells them apart, such as letter case. The file
// system is asked, and the names are never compared. Two plain files are one
// entry when they resolve to one path. A link resolves to the file it names,
// and so does a second link to that file, so two links that read alike are
// told apart another way. On macOS and Linux each name gives the device and
// inode of its entry, and two names that give one pair are one entry. A hard
// link is a second entry with the same pair, so the pair counts only when
// each name has one link. Otherwise, and on Windows, where stable Rust reads
// no such pair, the two are one entry only when their folder holds one link
// that reads so. With two such links there, a name can't be told from
// another spelling of either one, and it counts as an entry of its own.
fn same(a: &Path, b: &Path) -> bool {
	match (fs::read_link(a).ok(), fs::read_link(b).ok()) {
		(None, None) => fs::canonicalize(a)
			.and_then(|a| Ok(a == fs::canonicalize(b)?))
			.unwrap_or(false),
		(Some(to), Some(other)) if to == other => {
			#[cfg(unix)]
			{
				use std::os::unix::fs::MetadataExt;
				let id = |path: &Path| {
					let entry = fs::symlink_metadata(path).ok()?;
					(entry.nlink() == 1).then(|| (entry.dev(), entry.ino()))
				};
				if let (Some(a), Some(b)) = (id(a), id(b)) {
					return a == b;
				}
			}
			// An entry that can't be read could be the second link.
			let alike = |entry: &io::Result<fs::DirEntry>| match entry {
				Ok(entry) => fs::read_link(entry.path()).is_ok_and(|link| link == to),
				Err(_) => true,
			};
			let entries = a.parent().and_then(|dir| fs::read_dir(dir).ok());
			entries.is_some_and(|entries| entries.filter(alike).count() == 1)
		}
		_ => false,
	}
}

/// The folder that holds the playlists. Each one is a file named
/// `<name>.m3u8` in the folder itself, and subfolders are never searched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
	dir: PathBuf,
	library: Option<PathBuf>,
}

impl Store {
	pub fn new(dir: impl Into<PathBuf>) -> Self {
		Self {
			dir: dir.into(),
			library: None,
		}
	}

	/// Names the library folder, the second place a relative entry is looked
	/// for.
	pub fn library(mut self, dir: Option<&Path>) -> Self {
		self.library = dir.map(Path::to_path_buf);
		self
	}

	// Every operation goes through here, so a name is always a file in the
	// folder itself. A link there can name a file outside it, and a save
	// follows the link.
	fn file(&self, name: &str) -> Result<PathBuf> {
		check(name)?;
		Ok(self.dir.join(format!("{name}.{EXTENSION}")))
	}

	fn found(&self, name: &str) -> Result<PathBuf> {
		let file = self.file(name)?;
		ensure!(file.is_file(), "no playlist named {name:?}");
		Ok(file)
	}

	fn free(&self, name: &str) -> Result<PathBuf> {
		let file = self.file(name)?;
		ensure!(!file.exists(), BadName::taken(name));
		Ok(file)
	}

	/// The playlists' names, sorted. A folder that isn't there has none.
	pub fn names(&self) -> Result<Vec<String>> {
		let entries = match fs::read_dir(&self.dir) {
			Ok(entries) => entries,
			Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
			Err(e) => {
				let dir = self.dir.display().to_string();
				let (path, name, why) = (dir.clone(), dir, e.to_string());
				return Err(Fault { path, name, why }.into());
			}
		};
		let suffix = format!(".{EXTENSION}");
		let mut names: Vec<_> = entries
			.flatten()
			.filter_map(|entry| {
				let path = entry.path();
				let name = path.file_name()?.to_str()?.strip_suffix(&suffix)?;
				// A file whose name every other operation refuses isn't listed.
				(check(name).is_ok() && path.is_file()).then(|| name.to_owned())
			})
			.collect();
		names.sort();
		Ok(names)
	}

	/// The entries of the playlist `name`, in order.
	pub fn read(&self, name: &str) -> Result<Vec<PathBuf>> {
		Ok(self.load(name)?.0)
	}

	/// The entries of the playlist `name`, in order, and whether the playlist
	/// is locked. Both come from one read of the file, so the lock is never
	/// older or newer than the entries.
	pub fn load(&self, name: &str) -> Result<(Vec<PathBuf>, bool)> {
		let file = self.found(name)?;
		let loaded = load(&file, self.library.as_deref());
		Ok(loaded.map_err(|e| Fault::list(&file, name, e))?)
	}

	/// The entries of the playlist `name`, for a change to them. A locked
	/// playlist is refused, so no save writes out a relative entry that
	/// names no file. The error names the playlist by its name and not its
	/// path.
	pub fn unlocked(&self, name: &str) -> Result<Vec<PathBuf>> {
		let (entries, locked) = self.load(name)?;
		ensure!(!locked, Fault::locked(name));
		Ok(entries)
	}

	/// Refuses `track`, a row of the playlist `from`, on its way into another
	/// list, while `from` is locked and no file is at the track's path. The
	/// other list would take the dead path as an absolute line, and nothing
	/// would lock it. The reason is the one `from` gives for its own tracks.
	/// A list that can't be read can't say it isn't locked, so it lends no
	/// such track either, and the reason is the read's.
	pub fn lends(&self, from: &str, track: &Path) -> Result<()> {
		if !track.is_file() {
			let (_, locked) = self.load(from)?;
			ensure!(!locked, Fault::locked(from));
		}
		Ok(())
	}

	/// Says whether the names `a` and `b` name one file of the folder, as two
	/// spellings of a name do where the file system ignores what tells them
	/// apart. The file system is asked and the names are never compared, so
	/// a name with no file there is the same as no other.
	pub fn same(&self, a: &str, b: &str) -> bool {
		matches!((self.file(a), self.file(b)), (Ok(a), Ok(b)) if same(&a, &b))
	}

	/// Says whether `create` would take `name`, which it does when a playlist
	/// can have the name and none has it yet. The error is the one `create`
	/// gives for the name. Nothing is written, so a caller can refuse a name
	/// before it does the work of finding the entries.
	pub fn vacant(&self, name: &str) -> Result<()> {
		self.free(name).map(drop)
	}

	/// Makes the playlist `name` from `entries`. A name that exists is
	/// refused.
	pub fn create(&self, name: &str, entries: &[PathBuf]) -> Result<()> {
		write(&self.free(name)?, name, entries)
	}

	/// Replaces the entries of the playlist `name`.
	pub fn save(&self, name: &str, entries: &[PathBuf]) -> Result<()> {
		write(&self.found(name)?, name, entries)
	}

	/// Adds `entries` to the end of the playlist `name`. A locked playlist
	/// is refused.
	pub fn add(&self, name: &str, entries: &[PathBuf]) -> Result<()> {
		let mut all = self.unlocked(name)?;
		all.extend_from_slice(entries);
		self.save(name, &all)
	}

	/// Gives the playlist `from` the name `to`. A name that exists is
	/// refused, unless it is another spelling of `from` itself, as `Mix` is
	/// of `mix` where the file system ignores letter case.
	pub fn rename(&self, from: &str, to: &str) -> Result<()> {
		let (old, new) = (self.found(from)?, self.file(to)?);
		let fault = |why: &dyn fmt::Display| Fault::list(&old, from, why);
		if from == to || !same(&old, &new) {
			self.free(to)?;
			return Ok(fs::rename(&old, &new).map_err(|e| fault(&e))?);
		}
		// Both names are one entry, and a folder can answer a rename from one
		// spelling of an entry to another with success and rename nothing, as
		// Linux does on a folder that ignores letter case. So the entry goes
		// to a spare name first, and from there to `to`. The spare name
		// starts with a period and ends in `.tmp`, so no playlist has it. One
		// that is taken is stepped past and never renamed onto, because it
		// can be a playlist that a kill left there between the two steps.
		let spare = |n: u32| format!(".vibez-rename-{n}.tmp");
		let mut n = 0;
		while self.dir.join(spare(n)).symlink_metadata().is_ok() {
			n += 1;
		}
		let tmp = self.dir.join(spare(n));
		fs::rename(&old, &tmp).map_err(|e| fault(&e))?;
		let Err(why) = fs::rename(&tmp, &new) else {
			return Ok(());
		};
		// The first step is undone, so the playlist keeps the name it had.
		// When that fails too, the playlist stays under the spare name, and
		// the reason starts with that name, where the alert's cut at the
		// right can't take it.
		Err(match fs::rename(&tmp, &old) {
			Ok(()) => fault(&why),
			Err(left) => fault(&format!("left as {}: {left}, after {why}", spare(n))),
		}
		.into())
	}

	pub fn delete(&self, name: &str) -> Result<()> {
		let file = self.found(name)?;
		fs::remove_file(&file).map_err(|e| Fault::list(&file, name, e).into())
	}
}
