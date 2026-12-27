//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

pub mod playlist;
pub mod tags;

use std::{
	borrow::Cow,
	fs::{self, File},
	io::{self, BufReader},
	path::{self, Path, PathBuf},
	time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use lofty::{
	file::{AudioFile, FileType, TaggedFileExt},
	picture::{Picture, PictureType},
	probe::Probe,
	tag::{Accessor, Tag, TagType},
};

use playlist::{Fault, Store};

/// The extensions a folder search takes, compared without case. They are
/// the names the audio crate's default decoders give their formats, less
/// the names for video (`m4v`, `mov`, `ogv`, `ogx`, `ogm`) and for codecs
/// those decoders don't cover (`spx`, `opus`, `mp1`, `mp2`).
const EXTENSIONS: [&str; 12] = [
	"aac", "flac", "m4a", "m4b", "m4p", "m4r", "mp3", "mp4", "oga", "ogg", "wav", "wave",
];

/// One audio file's tags and its length. The picture stays in the file, so
/// a track is small.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
	pub path: PathBuf,
	pub artist: Option<String>,
	pub title: String,
	pub album: Option<String>,
	pub length: Duration,
	/// No file is at the path. A folder there is no file, and neither is a
	/// named pipe or a device.
	pub missing: bool,
}

// The file's content picks the format, and its extension only breaks a tie,
// because a file named on the command line can have any extension. Only a
// file is opened. A playlist written by hand can hold a named pipe, and an
// open of one waits for something to write to it, which would stop the tag
// worker for good.
fn open(path: &Path) -> Result<Probe<BufReader<File>>> {
	ensure!(path.is_file(), "{}: not a file", path.display());
	Ok(Probe::open(path)?.guess_file_type()?)
}

// An ID3v1 text without the spaces at its end. ID3v2.2.0 §A.2, ID3v1
// Implementation, pads a short field with $00 bytes, and the tag reader cuts
// those. It keeps the spaces of a field that is padded with spaces instead.
// A field of nothing but spaces is an empty one.
fn unpadded(text: &str) -> &str {
	text.trim_end_matches(' ')
}

impl Track {
	/// Reads the tags and the length. A file with no title, or one whose
	/// tags can't be read, has its file name as the title. Whether such a
	/// file plays is the player's to say. A file that isn't there is marked
	/// missing, and one that is there and holds no audio is not. A value
	/// shows as [`tags::Tags::read`] shows it, with several values joined by
	/// ` / ` and a line break as a space.
	pub fn read(path: &Path) -> Self {
		let name = path.file_name().unwrap_or(path.as_os_str());
		let mut track = Self {
			path: path.to_path_buf(),
			title: name.to_string_lossy().into_owned(),
			..Self::default()
		};
		let Some((length, texts)) = row(path) else {
			track.missing = !path.is_file();
			return track;
		};
		track.length = length;
		let [title, artist, album] = texts.map(|text| Some(text).filter(|text| !text.is_empty()));
		(track.artist, track.album) = (artist, album);
		if let Some(title) = title {
			track.title = title;
		}
		track
	}
}

// The length of the file at `path`, and its title, artist, and album as a
// list shows them, each empty when the file has none. An mp3 with an ID3 tag
// is read as the tag screen reads it. Any other file shows its main tag, or
// its first one.
fn row(path: &Path) -> Option<(Duration, [String; 3])> {
	let probe = open(path).ok()?;
	let file = match probe.file_type() {
		Some(FileType::Mpeg) => match tags::listed(probe.into_inner().into_inner())? {
			Ok(row) => return Some(row),
			Err(file) => file,
		},
		_ => probe.read().ok()?,
	};
	let mut texts = <[String; 3]>::default();
	if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
		let old = tag.tag_type() == TagType::Id3v1;
		let text = |text: Option<Cow<str>>| {
			let text = text.unwrap_or_default();
			tags::line(if old { unpadded(&text) } else { &text })
		};
		texts = [text(tag.title()), text(tag.artist()), text(tag.album())];
	}
	Some((file.properties().duration(), texts))
}

/// The bytes of the file's cover: the front cover when the tags hold one,
/// and their first picture when they don't.
pub fn picture(path: &Path) -> Option<Vec<u8>> {
	let file = open(path).ok()?.read().ok()?;
	let mut pictures = file.tags().iter().flat_map(Tag::pictures);
	let front = |picture: &&Picture| picture.pic_type() == PictureType::CoverFront;
	let picture = pictures.clone().find(front).or_else(|| pictures.next())?;
	Some(picture.data().to_vec())
}

/// Every file under `dir`, subfolders included, whose extension is in
/// `EXTENSIONS`, sorted by path. The paths are absolute, whether `dir` is or
/// not. The search fails only when `dir` itself can't be read.
pub fn search(dir: &Path) -> Result<Vec<PathBuf>> {
	scan(dir).with_context(|| dir.display().to_string())
}

// What `search` finds. The error is the read's own and names nothing, because
// each caller names the folder its own way.
fn scan(dir: &Path) -> io::Result<Vec<PathBuf>> {
	let entries = path::absolute(dir).and_then(fs::read_dir)?;
	let mut found = vec![];
	walk(entries, &mut found);
	found.sort();
	Ok(found)
}

// A subfolder or an entry that can't be read is skipped. The user named the
// folder above it, and one locked folder under that shouldn't cost every
// file beside it.
fn walk(entries: fs::ReadDir, found: &mut Vec<PathBuf>) {
	for entry in entries.flatten() {
		let path = entry.path();
		// A link to a folder isn't followed, so a loop of links can't hang
		// the search. A link to a file is.
		if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
			if let Ok(entries) = fs::read_dir(&path) {
				walk(entries, found);
			}
		} else if path.is_file() && audio(&path) {
			found.push(path);
		}
	}
}

fn audio(path: &Path) -> bool {
	path.extension()
		.and_then(|ext| ext.to_str())
		.is_some_and(|ext| {
			EXTENSIONS
				.iter()
				.any(|known| ext.eq_ignore_ascii_case(known))
		})
}

/// The paths the player's queue starts with: the command line's paths when
/// there are any, else the library folder, else nothing. A folder stands
/// for the files a search finds in it, and a playlist file for its entries.
/// Any other file named directly is taken whatever its extension. A path
/// that is neither a file nor a folder, such as a named pipe, is refused.
///
/// A relative path is made absolute first, so a track has one path wherever
/// it is listed. A playlist's entries come back as the playlist's read gave
/// them, because making a path absolute resolves a `..` on Windows only. A
/// relative entry with no file beside the playlist is looked for under
/// `library`.
pub fn queue(paths: &[PathBuf], library: Option<&Path>) -> Result<Vec<PathBuf>> {
	taken(paths, library, false)
}

/// The paths `--new` and `--add` write to a playlist. They are the queue's
/// paths, unless a playlist file among them is locked. Its unfound entries
/// would go into the other list as absolute paths that name nothing, so that
/// file is refused, and every path given with it. The reason starts with the
/// file's name and not its path, as a locked playlist's does.
pub fn unlocked(paths: &[PathBuf], library: Option<&Path>) -> Result<Vec<PathBuf>> {
	taken(paths, library, true)
}

// The paths `queue` and `unlocked` both give. `strict` refuses a locked
// playlist file.
fn taken(paths: &[PathBuf], library: Option<&Path>, strict: bool) -> Result<Vec<PathBuf>> {
	let roots: Vec<&Path> = match paths {
		[] => library.into_iter().collect(),
		_ => paths.iter().map(PathBuf::as_path).collect(),
	};
	let mut queue = vec![];
	for given in roots {
		// An error names the path as it was given.
		let named = || given.display().to_string();
		let root = &path::absolute(given).with_context(named)?;
		let kind = fs::metadata(root).with_context(named)?;
		if kind.is_dir() {
			queue.extend(scan(root).with_context(named)?);
		} else if !kind.is_file() {
			// A named pipe or a device. An open of a pipe waits for something
			// to write to it, so a read of one as a playlist or for its tags
			// would never return.
			bail!("{}: not a file or a folder", named());
		} else if playlist::is_file(root) {
			let (entries, locked) = playlist::load(root, library).with_context(named)?;
			let name = root.file_name().unwrap_or(root.as_os_str());
			let name = name.to_string_lossy();
			ensure!(!(strict && locked), "{name}: {}", playlist::LOCKED);
			queue.extend(entries);
		} else {
			queue.push(root.clone());
		}
	}
	Ok(queue)
}

/// What `pick` gives: the queue, the files under the library folder when
/// vibez has one, and the fault of a default library folder that can't be
/// read.
pub type Start = (Vec<PathBuf>, Option<Vec<PathBuf>>, Option<Fault>);

/// What vibez starts with. `playlist` is the playlist folder and the name
/// `--playlist` gave, and that playlist's entries are the queue, in the
/// file's order. With no playlist, `queue` picks from the other two.
///
/// The library folder is searched once. When the queue is that search, the
/// library's files are a copy of it. `defaulted` says `library` is the
/// folder `config::settle` filled in, which the user never named. When that
/// one can't be read, vibez has no library, a queue that would come from it
/// is empty, and the fault comes back for the alert. A written folder that
/// can't be read has no files, and that is fatal only when the queue comes
/// from it. A written path that names something else, such as a file, is
/// fatal then too, and is no library otherwise.
pub fn pick(
	paths: &[PathBuf],
	playlist: Option<(&Path, &str)>,
	library: Option<&Path>,
	defaulted: bool,
) -> Result<Start> {
	// What a playlist or the paths queue. It is read first, so a fault there
	// ends the start before the library is searched.
	let given = match playlist {
		Some((dir, name)) => Some(Store::new(dir).library(library).read(name)?),
		None if paths.is_empty() => None,
		None => Some(queue(paths, library)?),
	};
	let mut fault = None;
	let files = match library {
		None => None,
		Some(dir) if defaulted => match search(dir) {
			Ok(files) => Some(files),
			Err(e) => {
				fault = Some(Fault::folder(dir, e.root_cause()));
				None
			}
		},
		Some(dir) if fs::metadata(dir).is_ok_and(|kind| !kind.is_dir()) => {
			ensure!(given.is_some(), "{}: not a folder", dir.display());
			None
		}
		Some(_) if given.is_none() => Some(queue(&[], library)?),
		Some(dir) => Some(search(dir).unwrap_or_default()),
	};
	let queue = given.unwrap_or_else(|| files.clone().unwrap_or_default());
	Ok((queue, files, fault))
}
