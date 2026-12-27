//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	borrow::Cow,
	fmt,
	fs::{self, File, OpenOptions},
	io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom, Write},
	ops::Range,
	path::{Path, PathBuf},
	time::Duration,
};

use anyhow::{Result, anyhow, bail, ensure};
use lofty::{
	TextEncoding,
	aac::AacFile,
	config::{ParseOptions, ParsingMode},
	file::{AudioFile, FileType, TaggedFile, TaggedFileExt},
	id3::{
		v1::GENRES,
		v2::{CommentFrame, Frame, FrameId, Id3v2Tag, TextInformationFrame},
	},
	iff::{aiff::AiffFile, wav::WavFile},
	mpeg::MpegFile,
	picture::Picture,
	probe::Probe,
	tag::{Accessor, ItemKey, TagType, items::Timestamp},
};

/// Why a file that is not an mp3 can't be edited. An alert has a file reason
/// in front of the file's name, as `<reason>: <file name>`. An error of
/// [`save`] has the name first.
pub const NOT_MP3: &str = "read-only, vibez edits mp3 tags only";
/// Why a file whose tags can't be read can't be edited. A file that makes a
/// reader panic has this reason too.
pub const UNREADABLE: &str = "read-only, vibez can't read the file's tags";
/// Why a path with no file at it can't be edited.
pub const NO_FILE: &str = "read-only, no file";
/// Why a file with a second ID3v2 tag behind its first can't be edited.
pub const TWO_TAGS: &str = "read-only, the file holds two ID3v2 tags";
/// Why a file can't be edited when its tag's header sets a flag the tag's
/// version leaves undefined. Such a flag can change where the tag ends, so
/// a save could cut or move the audio.
pub const AUDIO_CHANGED: &str = "read-only, a save would change the file's audio";
/// Why a file that is locked, or that can't be opened for writing, can't be
/// edited. A read gives this reason, and a save gives [`FILE_LOCKED`].
pub const UNWRITABLE: &str = "read-only, the file is locked or has no write permission";
/// Why a save is refused when a written field does not read back from the
/// copy as typed. `<label>` stands for the field's label.
pub const FIELD_NOT_SAVED: &str = "not saved, <label> did not read back as typed";
/// Why a save is refused when the copy lost or changed another frame.
pub const FRAME_NOT_SAVED: &str = "not saved, the copy lost or changed a frame";
/// Why a save is refused when the frame of a field it edits may be bytes of
/// another frame's body. A save of the file's other fields still lands.
pub const FRAME_INSIDE: &str = "not saved, this field's frame may sit inside another frame";
/// Why a save is refused when the copy's audio is not the file's.
pub const AUDIO_NOT_SAVED: &str = "not saved, the copy's audio changed";
/// Why a save is refused when the file is locked, or when it can't be opened
/// for writing. The save makes no copy of such a file.
pub const FILE_LOCKED: &str = "not saved, the file is locked or read-only";
/// Why a save is refused when its copy can't be opened for writing. The copy
/// has the file's permission bits and the user for its owner, so the owner's
/// bits decide. A file that opens for writing through its group's bits or
/// everyone's passes the check behind [`FILE_LOCKED`] and is refused here.
pub const COPY_DENIED: &str = "not saved, the file's owner has no write permission";
/// Why a save is refused when the tag would be larger than its size field
/// can say.
pub const TOO_LARGE: &str = "not saved, the tag is too large";
/// What the reason of a failed save starts with when the copy can't be
/// removed. `<name>` stands for the copy's file name. The system's reason
/// follows, and then the reason the save failed.
pub const COPY_LEFT: &str = "the copy <name> is still there";
/// Why a field with several values can't be edited. Each field reason
/// follows the field's label, as `<label>: <reason>`.
pub const SEVERAL: &str = "read-only, the field holds several values";
/// Why a field with a line break can't be edited.
pub const LINE_BREAK: &str = "read-only, the field holds a line break";
/// Why a field can't be edited when its frame carries the read-only flag.
pub const FLAGGED: &str = "read-only, the field's frame is flagged read-only";
/// Why a typed track or disc is refused. The text follows the field's label.
pub const NUMBER: &str = "takes a number, or a number/total";
/// Why a typed date is refused. The text follows the field's label.
pub const DATE: &str = "takes a date like 1999, 1999-06, or 1999-06-25";

// ID3v2.3 Appendix A, Genre List from ID3v1. The genre byte of an ID3v1 tag
// is a place in this list, and a byte past its end names no genre.
const OLD_GENRES: [&str; 126] = [
	"Blues",
	"Classic Rock",
	"Country",
	"Dance",
	"Disco",
	"Funk",
	"Grunge",
	"Hip-Hop",
	"Jazz",
	"Metal",
	"New Age",
	"Oldies",
	"Other",
	"Pop",
	"R&B",
	"Rap",
	"Reggae",
	"Rock",
	"Techno",
	"Industrial",
	"Alternative",
	"Ska",
	"Death Metal",
	"Pranks",
	"Soundtrack",
	"Euro-Techno",
	"Ambient",
	"Trip-Hop",
	"Vocal",
	"Jazz+Funk",
	"Fusion",
	"Trance",
	"Classical",
	"Instrumental",
	"Acid",
	"House",
	"Game",
	"Sound Clip",
	"Gospel",
	"Noise",
	"AlternRock",
	"Bass",
	"Soul",
	"Punk",
	"Space",
	"Meditative",
	"Instrumental Pop",
	"Instrumental Rock",
	"Ethnic",
	"Gothic",
	"Darkwave",
	"Techno-Industrial",
	"Electronic",
	"Pop-Folk",
	"Eurodance",
	"Dream",
	"Southern Rock",
	"Comedy",
	"Cult",
	"Gangsta",
	"Top 40",
	"Christian Rap",
	"Pop/Funk",
	"Jungle",
	"Native American",
	"Cabaret",
	"New Wave",
	"Psychadelic",
	"Rave",
	"Showtunes",
	"Trailer",
	"Lo-Fi",
	"Tribal",
	"Acid Punk",
	"Acid Jazz",
	"Polka",
	"Retro",
	"Musical",
	"Rock & Roll",
	"Hard Rock",
	"Folk",
	"Folk-Rock",
	"National Folk",
	"Swing",
	"Fast Fusion",
	"Bebob",
	"Latin",
	"Revival",
	"Celtic",
	"Bluegrass",
	"Avantgarde",
	"Gothic Rock",
	"Progressive Rock",
	"Psychedelic Rock",
	"Symphonic Rock",
	"Slow Rock",
	"Big Band",
	"Chorus",
	"Easy Listening",
	"Acoustic",
	"Humour",
	"Speech",
	"Chanson",
	"Opera",
	"Chamber Music",
	"Sonata",
	"Symphony",
	"Booty Bass",
	"Primus",
	"Porn Groove",
	"Satire",
	"Slow Jam",
	"Club",
	"Tango",
	"Samba",
	"Folklore",
	"Ballad",
	"Power Ballad",
	"Rhythmic Soul",
	"Freestyle",
	"Duet",
	"Punk Rock",
	"Drum Solo",
	"Acapella",
	"Euro-House",
	"Dance Hall",
];

/// The fields of a tag that can be edited, in the order a screen lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
	Title,
	Artist,
	Album,
	AlbumArtist,
	Track,
	Disc,
	Date,
	Genre,
	Composer,
	Comment,
}

impl Field {
	/// Every field, in the order of [`Tags::fields`].
	pub const ALL: [Self; 10] = [
		Self::Title,
		Self::Artist,
		Self::Album,
		Self::AlbumArtist,
		Self::Track,
		Self::Disc,
		Self::Date,
		Self::Genre,
		Self::Composer,
		Self::Comment,
	];

	/// The name a screen and an alert give the field.
	pub fn label(self) -> &'static str {
		match self {
			Self::Title => "title",
			Self::Artist => "artist",
			Self::Album => "album",
			Self::AlbumArtist => "album artist",
			Self::Track => "track",
			Self::Disc => "disc",
			Self::Date => "date",
			Self::Genre => "genre",
			Self::Composer => "composer",
			Self::Comment => "comment",
		}
	}

	/// Checks a value typed into the field. A track or a disc is a number, or
	/// a number, a slash, and a total. A date is a timestamp of a day the
	/// calendar has, in a year other than 0000. An empty value clears the
	/// field, so it passes. The error starts with the field's label.
	pub fn check(self, text: &str) -> Result<()> {
		// ID3v2.4.0-frames §4.2.1, Identification frames. `TRCK` and `TPOS`
		// hold a numeric string, which a "/" and a total may follow.
		let number =
			|part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
		let (fits, reason) = match self {
			Self::Track | Self::Disc => {
				let (part, total) = text.split_once('/').unwrap_or((text, "0"));
				(number(part) && number(total), NUMBER)
			}
			Self::Date => (timestamp(text).is_some(), DATE),
			_ => return Ok(()),
		};
		ensure!(fits || text.is_empty(), "{}: {reason}", self.label());
		Ok(())
	}

	// The frame that holds the field as the reader names it, which is its
	// ID3v2.4 name. The reader gives the frames of an older tag these names
	// too.
	fn id(self) -> &'static str {
		self.ids(4)[0]
	}

	// The frames that hold the field in a tag of `version`, and a save of the
	// field replaces them all. ID3v2.4.0-frames §4.2, Text information
	// frames, and §4.10, Comments, name the frames of a v2.4 tag, and ID3v2.3
	// §4.2.1, Text information frames - details, has the same names but for
	// the date. That is a year in `TYER`, a day and a month in `TDAT`, and a
	// time in `TIME`, and the reader also takes a `TDRC` for it. ID3v2.2.0
	// §4.2.1 and §4.11 have the three character names, and `TRD` holds
	// recording dates as free text beside the other three. A tag can hold
	// many comment frames, and the comment is the first one the reader gives
	// whose description is empty.
	fn ids(self, version: u8) -> &'static [&'static str] {
		match (version, self) {
			(2, Self::Title) => &["TT2"],
			(2, Self::Artist) => &["TP1"],
			(2, Self::Album) => &["TAL"],
			(2, Self::AlbumArtist) => &["TP2"],
			(2, Self::Track) => &["TRK"],
			(2, Self::Disc) => &["TPA"],
			(2, Self::Date) => &["TYE", "TDA", "TIM", "TRD"],
			(2, Self::Genre) => &["TCO"],
			(2, Self::Composer) => &["TCM"],
			(2, Self::Comment) => &["COM"],
			(3, Self::Date) => &["TYER", "TDAT", "TIME", "TDRC"],
			(_, Self::Title) => &["TIT2"],
			(_, Self::Artist) => &["TPE1"],
			(_, Self::Album) => &["TALB"],
			(_, Self::AlbumArtist) => &["TPE2"],
			(_, Self::Track) => &["TRCK"],
			(_, Self::Disc) => &["TPOS"],
			(_, Self::Date) => &["TDRC"],
			(_, Self::Genre) => &["TCON"],
			(_, Self::Composer) => &["TCOM"],
			(_, Self::Comment) => &["COMM"],
		}
	}
}

/// One field's value as a screen shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Value {
	/// Several values are joined by ` / `, and a line break is a space.
	pub text: String,
	/// Why the field can't be edited: [`SEVERAL`], [`LINE_BREAK`], or
	/// [`FLAGGED`].
	pub locked: Option<&'static str>,
}

/// A frame outside the ten fields, or a picture. It shows and can't be
/// edited.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
	/// The frame's ID, or `picture` in a file that is not an mp3.
	pub name: String,
	/// What the frame holds, as one line. A picture gives its type and its
	/// size and keeps its bytes in the file.
	pub text: String,
}

/// The full tags of one file, as plain data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
	pub path: PathBuf,
	/// The ten fields, in the order of [`Field::ALL`].
	pub fields: [Value; 10],
	pub rows: Vec<Row>,
	/// The kind of file, and the version of an mp3's ID3v2 tag.
	pub format: String,
	pub length: Duration,
	/// Why the file can't be edited. An alert has the text in front of the
	/// file's name.
	pub locked: Option<String>,
}

impl Tags {
	/// Reads the full tags of the file at `path`. An mp3 with no ID3v2 tag
	/// shows the values of its ID3v1 tag when it has one. An mp3 is
	/// read-only when its tags can't be read, and also when it is locked or
	/// can't be opened for writing. The read takes the whole file into
	/// memory and writes nothing to disk.
	pub fn read(path: &Path) -> Self {
		let mut tags = Self {
			path: path.to_path_buf(),
			..Self::default()
		};
		match Source::read(path) {
			Ok(Source::Mp3(_, mp3)) => {
				let version = mp3.walk.as_ref().map(|walk| walk.version);
				tags.format = version.map_or("mp3".into(), |n| format!("mp3, ID3v2.{n}"));
				tags.length = mp3.file.properties().duration();
				tags.fields = mp3.fields();
				tags.rows = mp3.file.id3v2().map(rows).unwrap_or_default();
				// The date frames of a v2.2 tag that the date doesn't show
				// follow the reader's rows, which keep no place in the tag to
				// put them at.
				let undated = mp3.walk.as_ref().map(Walk::undated);
				tags.rows.extend(undated.unwrap_or_default());
				// The lock is looked up here and not in `Source::read`, so a
				// save makes its own check and gives its own reason. A lock
				// set or lifted later shows at the next read.
				let shut = || fixed(path).then(|| UNWRITABLE.into());
				tags.locked = mp3.locked.map(String::from).or_else(shut);
			}
			Ok(Source::Other(file, genre)) => {
				tags.generic(&file, genre);
				tags.locked = Some(NOT_MP3.into());
			}
			Err(reason) => tags.locked = Some(reason.into()),
		}
		tags
	}

	/// The value of one field.
	pub fn field(&self, field: Field) -> &Value {
		&self.fields[field as usize]
	}

	// A file that is not an mp3 shows what the reader's common tag type
	// gives. That type loses data on a save, and nothing here saves it. It
	// holds a genre reference of an ID3v2 tag as the reader's name for it
	// already, so `genre` is that tag's genre as `Source::read` named it.
	fn generic(&mut self, file: &TaggedFile, genre: Option<String>) {
		self.format = format!("{:?}", file.file_type()).to_lowercase();
		self.length = file.properties().duration();
		let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else {
			return;
		};
		let old = tag.tag_type() == TagType::Id3v1;
		let genre = genre.filter(|_| tag.tag_type() == TagType::Id3v2);
		let text = |key| {
			let text = tag.get_string(key).unwrap_or_default();
			line(if old { super::unpadded(text) } else { text })
		};
		let of = |number: Option<u32>, total: Option<u32>| match (number, total) {
			(Some(number), Some(total)) => format!("{number}/{total}"),
			(Some(number), None) => number.to_string(),
			_ => String::new(),
		};
		self.fields = Field::ALL.map(|field| Value {
			text: match field {
				Field::Title => text(ItemKey::TrackTitle),
				Field::Artist => text(ItemKey::TrackArtist),
				Field::Album => text(ItemKey::AlbumTitle),
				Field::AlbumArtist => text(ItemKey::AlbumArtist),
				Field::Track => of(tag.track(), tag.track_total()),
				Field::Disc => of(tag.disk(), tag.disk_total()),
				Field::Date => Some(text(ItemKey::RecordingDate))
					.filter(|date| !date.is_empty())
					.unwrap_or_else(|| text(ItemKey::Year)),
				// The reader names an ID3v1 tag's genre byte from its own list,
				// which goes on past Appendix A's end. A byte from there
				// names no genre.
				Field::Genre if old => named(&text(ItemKey::Genre)).unwrap_or_default().into(),
				Field::Genre => match &genre {
					Some(genre) => line(genre),
					None => text(ItemKey::Genre),
				},
				Field::Composer => text(ItemKey::Composer),
				Field::Comment => text(ItemKey::Comment),
			},
			locked: None,
		});
		self.rows = tag
			.pictures()
			.iter()
			.map(|picture| Row {
				name: "picture".into(),
				text: size(picture),
			})
			.collect();
	}
}

/// Why a save failed, and whether the fault is the file's or one value's.
/// The text can't say which, because a file can have a field's label as its
/// name. So a caller that words the two differently goes by the kind.
#[derive(Debug)]
pub enum SaveError {
	/// The file can't be saved. It holds the file's name and the reason, and
	/// its text is `<file name>: <reason>`.
	File(String, String),
	/// One value is refused. It holds the text, `<label>: <reason>`.
	Field(String),
}

impl fmt::Display for SaveError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::File(name, why) => write!(f, "{name}: {why}"),
			Self::Field(text) => f.write_str(text),
		}
	}
}

impl std::error::Error for SaveError {}

/// Saves `edits` to the mp3 at `path`. Each is a field and its new value,
/// and an empty value clears the field. The save writes a frame for each
/// edit and copies every other frame of the tag byte for byte. The new tag
/// goes into a copy beside the file, and the copy replaces the file only
/// once it reads back right, so a save that fails leaves the file as it was.
/// An error starts with the file's name, or with the field's label when one
/// value is refused, and its kind says which of the two it is.
pub fn save(path: &Path, edits: &[(Field, String)]) -> Result<(), SaveError> {
	let refused = |err: anyhow::Error| SaveError::Field(format!("{err:#}"));
	for (field, text) in edits {
		field.check(text).map_err(refused)?;
	}
	let name = path.file_name().unwrap_or(path.as_os_str());
	let name = name.to_string_lossy();
	let file = |why: &str| SaveError::File(name.to_string(), why.into());
	// A link stays a link. The copy goes beside the file the link names,
	// and that file is the one replaced.
	let real = fs::canonicalize(path).unwrap_or_else(|_| path.into());
	let path = real.as_path();
	let (bytes, mut mp3) = match Source::read(path) {
		Ok(Source::Mp3(bytes, mp3)) => (bytes, mp3),
		Ok(Source::Other(..)) => return Err(file(NOT_MP3)),
		Err(reason) => return Err(file(reason)),
	};
	if let Some(reason) = mp3.locked {
		return Err(file(reason));
	}
	if fixed(path) {
		return Err(file(FILE_LOCKED));
	}
	let fields = mp3.fields();
	for (field, _) in edits {
		if let Some(reason) = fields[*field as usize].locked {
			return Err(SaveError::Field(format!("{}: {reason}", field.label())));
		}
	}
	// A file with no ID3v2 tag gains a v2.4 one. The values its ID3v1 tag
	// shows go into the new tag with the edits, so the fields read after the
	// save as they did before it.
	let edited = |field: Field| edits.iter().any(|(named, _)| *named == field);
	let shown = Field::ALL.into_iter().zip(fields);
	let shown = shown.filter(|(field, value)| !value.text.is_empty() && !edited(*field));
	let carried = shown.map(|(field, value)| (field, value.text));
	let writes: Vec<_> = match &mp3.walk {
		None => carried.chain(edits.iter().cloned()).collect(),
		Some(_) => edits.to_vec(),
	};
	// A clear of the comment removes the comment the reader shows, so the
	// reader's next one is what the field shows once the save lands.
	let next = mp3.file.id3v2().and_then(|tag| comments(tag).nth(1));
	let next = next.map(|next| line(&next.content)).unwrap_or_default();
	let old = mp3.walk.take().unwrap_or_else(Walk::new);
	let (lead, end) = (old.lead, old.end);
	let new = old.edit(&writes, mp3.file.id3v2());
	let (new, tag) = new.map_err(|err| file(&format!("{err:#}")))?;
	let tmp = path.with_file_name(copy_name(path));
	let copy = Copy {
		tmp: &tmp,
		lead: &bytes[..lead],
		rest: &bytes[end..],
		new: &new,
		tag: &tag,
		writes: &writes,
		edits,
		next: &next,
		old: mp3.file.id3v1().and_then(|_| bytes.last_chunk()),
	};
	copy.replace(path).map_err(|err| {
		// A step the system refused fails with the system's own text, which
		// doesn't say what became of the save. It gets the lead the save's
		// own reasons start with.
		let err = match err.downcast_ref::<io::Error>() {
			Some(err) => format!("not saved, {err}"),
			None => format!("{err:#}"),
		};
		match fs::remove_file(&tmp) {
			// A copy that stays is as large as the file, so the reason starts
			// with its name, where the alert's cut at the right can't take it.
			Err(why) if tmp.symlink_metadata().is_ok() => {
				let left = COPY_LEFT.replace("<name>", &copy_name(path));
				file(&format!("{left}: {why}, after {err}"))
			}
			_ => file(&err),
		}
	})
}

// The name of the copy a save makes beside the file at `path`: `.vibez-`,
// sixteen hex digits, and `.tmp`. A copy named after the file would be too
// long for a file whose own name is near the system's limit. The digits are
// a hash of the file's name, so each file has one name for its copy, and a
// copy an earlier save left behind is found and replaced. RFC 9923 (The FNV
// Non-Cryptographic Hash Algorithm) §2, FNV Basics, gives the FNV-1a hash,
// and §5, FNV Constants, its 64 bit offset basis and prime. The standard
// library's own hasher may change from one release to the next.
fn copy_name(path: &Path) -> String {
	let name = path.file_name().unwrap_or(path.as_os_str());
	let hash = name
		.as_encoded_bytes()
		.iter()
		.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
			(hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
		});
	format!(".vibez-{hash:016x}.tmp")
}

// Whether the file is one no save can replace. The copy takes the file's
// permission bits, and on macOS its flags. So nothing can write the copy of
// a file that can't be written, and nothing can remove the copy of a flagged
// one. The system says whether the file can be written, by an open of it
// that writes nothing. The owner's write bit alone would refuse the
// superuser, who can write a file without it.
fn fixed(path: &Path) -> bool {
	let open = OpenOptions::new().write(true).open(path).is_ok();
	// chflags(2), with the values from macOS's `sys/stat.h`. `UF_IMMUTABLE`,
	// $2, is the lock that Finder's Locked box sets, and a file with
	// `UF_APPEND`, $4, can only grow. `SF_IMMUTABLE`, $20000, and
	// `SF_APPEND`, $40000, are the same two flags as the superuser sets
	// them.
	#[cfg(target_os = "macos")]
	let open = open
		&& fs::metadata(path).is_ok_and(|about| {
			std::os::macos::fs::MetadataExt::st_flags(&about) & 0x0006_0006 == 0
		});
	!open
}

// Why the open of a save's copy for writing failed. The system's "permission
// denied" says nothing of the owner's bits that cause it there, so that one
// failure gets the save's own reason. Any other stays the system's error,
// which `save` words.
fn denied(err: io::Error) -> anyhow::Error {
	match err.kind() {
		io::ErrorKind::PermissionDenied => anyhow!(COPY_DENIED),
		_ => err.into(),
	}
}

// The name ID3v2.3 Appendix A, Genre List from ID3v1, gives the genre that
// the reader's list calls `name`. The two lists spell some of the 126
// differently. The reader's list goes on past Appendix A's end, and a name
// from there has none in Appendix A, which is `None`.
fn named(name: &str) -> Option<&'static str> {
	let at = GENRES.iter().position(|genre| *genre == name)?;
	OLD_GENRES.get(at).copied()
}

// A genre the reader named for a number in an ID3v2 tag, by Appendix A's
// name. A name from past Appendix A's end stays as it is, since Appendix A
// has none for it.
fn spec(name: String) -> String {
	named(&name).map_or(name, Into::into)
}

// The names of a genre as the reader takes them from a typed text, so `17`
// and `(17)` are both `Rock`.
fn genre(text: &str) -> String {
	let id = FrameId::Valid(Cow::Borrowed(Field::Genre.id()));
	let mut tag = Id3v2Tag::default();
	tag.insert(Frame::Text(TextInformationFrame::new(
		id,
		TextEncoding::UTF8,
		text.to_string(),
	)));
	value(&tag, Field::Genre).text
}

// The bytes of the ID3v1 tag `old` that hold `field`. ID3v2.2.0 §A.2, ID3v1
// Implementation: "TAG", a title, an artist, and an album of 30 bytes each,
// a year of 4, a comment of 30, and a genre byte. §A.4, Track addition -
// ID3v1.1: when the comment's 29th byte is $00 and its 30th is not, the
// 30th is a track and the comment is 28 bytes. A tag whose comment runs
// into its 29th byte has no byte for a track.
fn old_span(field: Field, old: &[u8; 128]) -> Range<usize> {
	match field {
		Field::Title => 3..33,
		Field::Artist => 33..63,
		Field::Album => 63..93,
		Field::Date => 93..97,
		Field::Comment if old[125] == 0 && old[126] != 0 => 97..125,
		Field::Comment => 97..127,
		Field::Track if old[125] == 0 => 126..127,
		Field::Genre => 127..128,
		_ => 0..0,
	}
}

// The ID3v1 tag `old` with the typed values in it. Each value goes into the
// bytes of its own field, and every other byte stays as it is.
fn set_old(mut old: [u8; 128], edits: &[(Field, String)]) -> [u8; 128] {
	// The track goes in last. A comment the same save cuts short leaves it
	// its byte, whatever the order of the edits.
	let mut edits: Vec<_> = edits.iter().collect();
	edits.sort_by_key(|(field, _)| *field == Field::Track);
	for (field, text) in edits {
		let span = old_span(*field, &old);
		let held = &mut old[span];
		match field {
			// A number the one byte can't hold is no track, which is $00.
			Field::Track => {
				let number = text.split('/').next().and_then(|n| n.parse().ok());
				held.fill(number.unwrap_or(0));
			}
			// The genre is its place in the list of ID3v2.3 Appendix A, by
			// that list's name for it or by the reader's. A genre outside
			// the list is $FF. No ID3 document names a byte for no genre,
			// so $FF stands on xero's decision and on no document.
			Field::Genre => {
				let name = genre(text);
				let place = |names: &[&str]| {
					let mut names = names.iter();
					names.position(|genre| genre.eq_ignore_ascii_case(&name))
				};
				let at = place(&OLD_GENRES).or_else(|| place(&GENRES[..OLD_GENRES.len()]));
				held.fill(at.and_then(|at| u8::try_from(at).ok()).unwrap_or(0xff));
			}
			// A value is cut to its field's width, so a date leaves its
			// year, and the comment is cut to the 28 bytes it has beside a
			// track. A character outside ISO-8859-1 becomes `?`.
			_ => {
				let wide = if *field == Field::Comment { 28 } else { 30 };
				let bytes = text.chars().take(wide);
				let mut bytes = bytes.map(|c| u8::try_from(c).unwrap_or(b'?'));
				held.fill_with(|| bytes.next().unwrap_or(0));
			}
		}
	}
	old
}

// ID3v2.4.0-structure §4, ID3v2 frame overview. A timestamp is yyyy,
// yyyy-MM, yyyy-MM-dd, yyyy-MM-ddTHH, yyyy-MM-ddTHH:mm, or
// yyyy-MM-ddTHH:mm:ss. A year of 0000 is refused, and so is a day its month
// lacks.
fn timestamp(text: &str) -> Option<Timestamp> {
	// The mark in front of each part after the year, and the part's range.
	const PARTS: [(u8, u8, u8); 5] = [
		(b'-', 1, 12),
		(b'-', 1, 31),
		(b'T', 0, 23),
		(b':', 0, 59),
		(b':', 0, 59),
	];
	let digits = |from: usize, to: usize| {
		let part = text.get(from..to)?;
		let plain = part.bytes().all(|byte| byte.is_ascii_digit());
		plain.then(|| part.parse::<u16>().ok()).flatten()
	};
	let year = digits(0, 4)?;
	let mut parts = [None; 5];
	let mut at = 4;
	for (part, (mark, low, high)) in parts.iter_mut().zip(PARTS) {
		if at == text.len() {
			break;
		}
		let number = u8::try_from(digits(at + 1, at + 3)?).ok()?;
		if text.as_bytes()[at] != mark || !(low..=high).contains(&number) {
			return None;
		}
		*part = Some(number);
		at += 3;
	}
	let [month, day, hour, minute, second] = parts;
	// ID3v2.4.0-structure §4 bases a timestamp on ISO 8601, whose calendar
	// is the Gregorian one. A century is a leap year only when 400 divides
	// it.
	let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
	let last = match month {
		Some(2) if leap => 29,
		Some(2) => 28,
		Some(4 | 6 | 9 | 11) => 30,
		_ => 31,
	};
	let real = year != 0 && day.is_none_or(|day| day <= last);
	(real && at == text.len()).then_some(Timestamp {
		year,
		month,
		day,
		hour,
		minute,
		second,
	})
}

// What one save writes, and what it checks the copy against.
struct Copy<'a> {
	tmp: &'a Path,
	// The bytes the file holds in front of its ID3v2 tag, which are all $00,
	// and the bytes that follow the tag: the audio and the tags behind it.
	lead: &'a [u8],
	rest: &'a [u8],
	// The tag to write, with each frame the file's tag keeps and each frame
	// a write makes, and its bytes.
	new: &'a Walk,
	tag: &'a [u8],
	// Each field the new tag holds a fresh frame for, and the edits among
	// them.
	writes: &'a [(Field, String)],
	edits: &'a [(Field, String)],
	// What the comment field shows once a clear of it lands.
	next: &'a str,
	// The file's ID3v1 tag, its last 128 bytes, when it holds one.
	old: Option<&'a [u8; 128]>,
}

impl Copy<'_> {
	// The order is what keeps the file safe: copy the file, write the new tag
	// and what follows it into the copy, with the edited fields in the copy's
	// ID3v1 tag, read the copy back, compare every frame with the frames the
	// file held, then the written fields, then the audio and the ID3v1 tag,
	// flush the copy, and rename it over the file. Only the copy is ever
	// written, and the caller removes the copy when a step fails.
	fn replace(&self, path: &Path) -> Result<()> {
		// An ID3v1 tag is the last 128 bytes of what follows the ID3v2 tag,
		// and a file too short to hold them there is not saved.
		let cut = if self.old.is_some() { 128 } else { 0 };
		let Some(at) = self.rest.len().checked_sub(cut) else {
			bail!(AUDIO_NOT_SAVED);
		};
		let tag = self.tag;
		// A leftover copy carries vibez's name, so it goes. It goes before
		// the copy is made, and one that stays stops the save, so a leftover
		// link is never written through.
		if let Err(err) = fs::remove_file(self.tmp)
			&& self.tmp.symlink_metadata().is_ok()
		{
			bail!(err);
		}
		// The system makes the copy, so the copy has what the system keeps
		// of a file beside its bytes. On macOS that is its extended
		// attributes and its creation time, among other things. The copy's
		// bytes are then written anew. The tag goes to the start of the
		// file, and the bytes that led it follow it, so none is lost.
		fs::copy(path, self.tmp)?;
		let copy = OpenOptions::new().read(true).write(true).open(self.tmp);
		let mut copy = copy.map_err(denied)?;
		copy.set_len(0)?;
		let new = self.old.map(|old| set_old(*old, self.edits));
		for part in [tag, self.lead, &self.rest[..at]] {
			copy.write_all(part)?;
		}
		copy.write_all(new.as_ref().map_or(&[][..], |new| &new[..]))?;
		let mut saved = Vec::new();
		copy.rewind()?;
		copy.read_to_end(&mut saved)?;

		// The copy's tag is walked from its bytes, and it holds the frames
		// the file's tag held, each with the header and the body the first
		// walk gave it, and the frames of the writes. A save that leaves no
		// frame writes no tag.
		let read = Mp3::read(&saved).ok_or_else(|| anyhow!(FRAME_NOT_SAVED))?;
		let shape = (!tag.is_empty()).then_some(self.new);
		ensure!(
			read.locked.is_none() && read.walk.as_ref() == shape,
			FRAME_NOT_SAVED
		);
		let fields = read.fields();
		for (field, text) in self.writes {
			// The genre is compared by its names, so a typed `17` may come
			// back as `Rock`.
			let typed = match field {
				Field::Genre => genre(text),
				// A clear removes the comment the field shows. A comment in
				// another language keeps its frame, and the field shows it
				// next.
				Field::Comment if text.is_empty() => self.next.into(),
				_ => text.clone(),
			};
			let label = field.label();
			ensure!(
				fields[*field as usize].text == typed,
				FIELD_NOT_SAVED.replace("<label>", label)
			);
		}
		// What follows the ID3v2 tag comes back byte for byte. In the ID3v1
		// tag, only a byte of a field that an edit names may differ.
		let after = saved[tag.len()..].strip_prefix(self.lead);
		let after = after.ok_or_else(|| anyhow!(AUDIO_NOT_SAVED))?;
		let named = |byte: usize| {
			let fields = self.edits.iter().map(|(field, _)| *field);
			let mut spans = fields.filter_map(|field| Some(old_span(field, self.old?)));
			spans.any(|span| span.contains(&byte))
		};
		let kept = |byte: usize| after[byte] == self.rest[byte] || named(byte - at);
		ensure!(
			after.len() == self.rest.len()
				&& after[..at] == self.rest[..at]
				&& (at..after.len()).all(kept),
			AUDIO_NOT_SAVED
		);

		copy.sync_all()?;
		drop(copy);
		fs::rename(self.tmp, path)?;
		Ok(())
	}
}

// A file as a read and a save both need it.
enum Source {
	// An mp3's bytes and what they hold.
	Mp3(Vec<u8>, Box<Mp3>),
	// A file that is no mp3, and the first genre of its ID3v2 tag as `value`
	// names it, when it is a kind of file whose ID3v2 tag the reader gives.
	Other(TaggedFile, Option<String>),
}

impl Source {
	// The error is the reason nothing of the file can be shown. As in `open`,
	// the file's content picks the format and its extension breaks a tie. And
	// as there, only a file is opened, because an open of a named pipe waits
	// for something to write to it.
	fn read(path: &Path) -> Result<Self, &'static str> {
		let reason = || match path.is_file() {
			true => UNREADABLE,
			false => NO_FILE,
		};
		if !path.is_file() {
			return Err(NO_FILE);
		}
		let probe = Probe::open(path).map_err(|_| reason())?;
		let probe = probe.guess_file_type().map_err(|_| reason())?;
		// The reader's common type holds a genre reference of an ID3v2 tag
		// as the reader's name for it, as if the tag held that name as
		// text. So an AAC, an AIFF, and a WAV file are read as their own
		// types, which give the tag itself. Any other kind is read as the
		// common type.
		let other = match probe.file_type() {
			Some(FileType::Mpeg) => None,
			Some(FileType::Aac) => Some(Self::other(probe, AacFile::id3v2)),
			Some(FileType::Aiff) => Some(Self::other(probe, AiffFile::id3v2)),
			Some(FileType::Wav) => Some(Self::other(probe, WavFile::id3v2)),
			_ => Some(probe.read().ok().map(|file| Self::Other(file, None))),
		};
		if let Some(other) = other {
			return other.ok_or_else(reason);
		}
		let bytes = fs::read(path).map_err(|_| reason())?;
		let mp3 = Mp3::read(&bytes).ok_or(UNREADABLE)?;
		Ok(Self::Mp3(bytes, Box::new(mp3)))
	}

	// The file in `probe` read as `F`, its own type, as the probe's read
	// would read it. `tag` gives the ID3v2 tag of an `F`.
	fn other<F: AudioFile + Into<TaggedFile>>(
		probe: Probe<BufReader<File>>,
		tag: fn(&F) -> Option<&Id3v2Tag>,
	) -> Option<Self> {
		let file = F::read_from(&mut probe.into_inner(), ParseOptions::new()).ok()?;
		let genre = tag(&file).and_then(|tag| genres(tag).into_iter().next());
		Some(Self::Other(file.into(), genre))
	}
}

// An mp3 as the tag reader gives it, with what its own bytes say.
struct Mp3 {
	file: MpegFile,
	// The file's ID3v2 tag, when it has one the model can walk.
	walk: Option<Walk>,
	// Why a save would not be safe.
	locked: Option<&'static str>,
}

impl Mp3 {
	fn read(bytes: &[u8]) -> Option<Self> {
		// A tag is read where the file starts, or behind $00 bytes. Some
		// programs put such bytes in front of the tag.
		let lead = bytes.iter().take_while(|byte| **byte == 0).count();
		let tagged = bytes[lead..].starts_with(b"ID3");
		let walk = tagged.then(|| walk(bytes, lead)).flatten();
		let fed = |walk: &Walk| Some([&walk.fed(bytes)?[..], &bytes[walk.end..]].concat());
		let view = walk.as_ref().and_then(fed);
		let view = view.as_deref().unwrap_or(bytes);
		// A tag the reader took only in part shows, and the file can't be
		// edited.
		let (file, whole) = mpeg(&mut Cursor::new(view))?;
		let locked = match &walk {
			_ if !whole => Some(UNREADABLE),
			// The reader also finds a tag behind other bytes than $00, and
			// the model reads no tag there. Such a tag shows as the reader
			// gives it, and the file can't be edited.
			None if tagged || file.id3v2().is_some() => Some(UNREADABLE),
			None => None,
			// ID3v2.3 §3.1, ID3v2 header: a tag with an undefined flag set
			// might not be readable for a parser that doesn't know the flag.
			Some(walk) if walk.flags & !walk.known() != 0 => Some(AUDIO_CHANGED),
			// The reader takes the file's last 128 bytes for an ID3v1 tag
			// when they start with "TAG". Here they start inside the ID3v2
			// tag, so one of the two tags is not what it seems.
			Some(walk) if file.id3v1().is_some() && bytes[walk.end..].len() < 128 => {
				Some(UNREADABLE)
			}
			// The reader merges a second tag into the first, so the second
			// is found here by its header.
			Some(walk) if bytes[walk.end..].starts_with(b"ID3") => Some(TWO_TAGS),
			Some(_) => None,
		};
		Some(Self { file, walk, locked })
	}

	// The ten fields as a screen shows them, in the order of `Field::ALL`.
	fn fields(&self) -> [Value; 10] {
		let Some(walk) = &self.walk else {
			return match self.file.id3v2() {
				Some(tag) => Field::ALL.map(|field| value(tag, field)),
				None => self.old(),
			};
		};
		let none = Id3v2Tag::default();
		let tag = self.file.id3v2().unwrap_or(&none);
		Field::ALL.map(|field| {
			let mut value = match (walk.version, field) {
				(2, Field::Date) => shown(&walk.date().0),
				_ => value(tag, field),
			};
			// ID3v2.3 §3.3.1, Frame header flags: a frame flagged read only
			// shouldn't change without knowing why it was flagged. So the
			// field is locked, and a save copies the frame as it is.
			let frames = spots(walk.version, &walk.frames, field, Some(tag)).into_iter();
			let mut frames = frames.map(|at| &walk.frames[at]);
			if value.locked.is_none() && frames.any(|frame| status(walk.version, frame) & 0x20 != 0)
			{
				value.locked = Some(FLAGGED);
			}
			value
		})
	}

	// The fields of a file with no ID3v2 tag, from its ID3v1 tag when it has
	// one: the title, artist, album, year, track, and genre. The reader
	// gives no year that isn't four digits and no track of $00. The three
	// texts lose the spaces that pad them here, so the first save, which
	// carries these values into the new tag, writes none.
	fn old(&self) -> [Value; 10] {
		let Some(old) = self.file.id3v1() else {
			return Default::default();
		};
		let name = |genre: u8| OLD_GENRES.get(usize::from(genre)).copied();
		let text = |text: &Option<String>| text.as_deref().map(|text| super::unpadded(text).into());
		Field::ALL.map(|field| {
			shown(
				&match field {
					Field::Title => text(&old.title),
					Field::Artist => text(&old.artist),
					Field::Album => text(&old.album),
					// The date check refuses the year 0000, so it shows as none.
					Field::Date => old
						.year
						.filter(|year| *year != 0)
						.map(|year| format!("{year:04}")),
					Field::Track => old.track_number.map(|track| track.to_string()),
					Field::Genre => old.genre.and_then(name).map(String::from),
					_ => None,
				}
				.unwrap_or_default(),
			)
		})
	}
}

// The reader's read of an mp3, and whether it took every frame of the tag.
// One frame the reader can't parse fails its read of the whole file. Its
// relaxed mode skips such a frame, so the rest of the tag still shows.
fn mpeg(view: &mut (impl Read + Seek)) -> Option<(MpegFile, bool)> {
	if let Ok(file) = MpegFile::read_from(view, ParseOptions::new()) {
		return Some((file, true));
	}
	view.rewind().ok()?;
	let relaxed = ParseOptions::new().parsing_mode(ParsingMode::Relaxed);
	Some((MpegFile::read_from(view, relaxed).ok()?, false))
}

/// What a list's row shows of the mp3 in `file`: its length, and its title,
/// artist, and album as [`Tags::read`] gives them, each empty when the tag
/// has none. The read takes the ID3v2 tag into memory. It leaves the audio in
/// the file, and it only counts the $00 bytes in front of the tag. `Err` is
/// an mp3 with neither ID3 tag, as the reader's common type has it. The ten
/// fields are empty for such a file, and a list shows what another tag of it
/// holds.
pub(super) fn listed(file: File) -> Option<Result<(Duration, [String; 3]), TaggedFile>> {
	let mut file = BufReader::new(file);
	let (mut head, lead) = head(&mut file).ok()?;
	// The walk is of the tag alone, so its `lead` is 0 and its `end` is the
	// tag's length.
	let walk = walk(&head, 0);
	// As in `Mp3::read`, the reader gets the tag as a save would write it,
	// the $00 bytes that led it, and what follows it. Here only the tag is in
	// memory. The $00 bytes are a count, and the rest comes from the file. A
	// file with no tag the walk takes goes to the reader as it is.
	let (front, gap, from) = match &walk {
		Some(walk) => {
			head.truncate(walk.end);
			(walk.fed(&head).unwrap_or(head), lead, lead + walk.end)
		}
		None => (Vec::new(), 0, 0),
	};
	let view = Joined {
		front,
		gap: gap as u64,
		back: file.into_inner(),
		from: from as u64,
		at: 0,
	};
	let (file, _) = mpeg(&mut BufReader::new(view))?;
	if file.id3v2().is_none() && file.id3v1().is_none() {
		return Some(Err(file.into()));
	}
	let length = file.properties().duration();
	let locked = None;
	let [title, artist, album, ..] = Mp3 { file, walk, locked }.fields();
	Some(Ok((length, [title.text, artist.text, album.text])))
}

// The ID3v2 tag of the mp3 in `file` as `walk` needs it, and the count of
// $00 bytes in front of it. The bytes are the tag and the one byte behind it
// that `spare` looks at. The $00 bytes are only counted, so a file with many
// of them takes none into memory. The bytes are empty when no tag that
// `walk` takes follows the $00 bytes. A tag that runs past the file's end is
// no such tag, and a read for it would take the whole file.
fn head(file: &mut BufReader<File>) -> io::Result<(Vec<u8>, usize)> {
	file.rewind()?;
	let mut lead = 0;
	loop {
		let held = file.fill_buf()?;
		let zeros = held.iter().take_while(|byte| **byte == 0).count();
		let more = zeros > 0 && zeros == held.len();
		file.consume(zeros);
		lead += zeros;
		if !more {
			break;
		}
	}
	let mut header = Vec::new();
	file.by_ref().take(10).read_to_end(&mut header)?;
	let length = file.get_ref().metadata()?.len();
	let fits = |(size, footer): &(usize, usize)| (lead + 10 + size + footer) as u64 <= length;
	let Some((size, footer)) = span(&header).filter(fits) else {
		return Ok((Vec::new(), lead));
	};
	let rest = (size + footer + 1) as u64;
	file.by_ref().take(rest).read_to_end(&mut header)?;
	Ok((header, lead))
}

// A file as the reader gets it for a list's row: `front` from memory, `gap`
// bytes of $00 that are held nowhere, and behind them the file's bytes from
// `from` on.
struct Joined {
	front: Vec<u8>,
	gap: u64,
	back: File,
	from: u64,
	// Where the next read starts.
	at: u64,
}

impl Read for Joined {
	fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
		let front = self.front.len() as u64;
		let back = front + self.gap;
		let count = if self.at < front {
			(&self.front[self.at as usize..]).read(buf)?
		} else if self.at < back {
			io::repeat(0).take(back - self.at).read(buf)?
		} else {
			self.back
				.seek(SeekFrom::Start(self.from + self.at - back))?;
			self.back.read(buf)?
		};
		self.at += count as u64;
		Ok(count)
	}
}

impl Seek for Joined {
	fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
		let at = match to {
			SeekFrom::Start(at) => Some(at),
			SeekFrom::Current(by) => self.at.checked_add_signed(by),
			SeekFrom::End(by) => {
				let back = self.back.metadata()?.len().saturating_sub(self.from);
				(self.front.len() as u64 + self.gap + back).checked_add_signed(by)
			}
		};
		// A place in front of the start is an error, as it is in a file.
		self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
		Ok(self.at)
	}
}

// An ID3v2 tag as its bytes hold it, and as a save writes it.
#[derive(PartialEq)]
struct Walk {
	// The tag's major version, 2, 3, or 4, and its revision.
	version: u8,
	revision: u8,
	// The flags of the tag's header.
	flags: u8,
	// The count of $00 bytes in front of the tag, and where the tag ends in
	// the file.
	lead: usize,
	end: usize,
	// Each frame, in the tag's order. The tag reader keeps one of a set of
	// repeated frames and skips an empty one, and this list holds them all.
	frames: Vec<Held>,
	// The count of bytes between the last frame and the tag's end.
	padding: usize,
}

// One frame as the tag's bytes hold it, which is how a save copies it.
struct Held {
	id: String,
	// The frame's header, as the file holds it in every case but two. The
	// size of a v2.4 frame is synchsafe here, though the file may hold a
	// plain number. And a frame of a v2.4 tag that is unsynchronised as a
	// whole has its own flag for that set.
	head: Vec<u8>,
	// The body as the file holds it. In a v2.2 or a v2.3 tag that is
	// unsynchronised as a whole, it is the body without that.
	body: Vec<u8>,
	// Whether the frame may be bytes of an earlier frame's body, as `nest`
	// finds. A save never drops such a frame and never replaces it.
	inner: bool,
}

// Two frames are the same when their bytes are. A save compares the frames
// of its copy with the frames it wrote, and where `nest` finds a frame in
// the copy's tag is no part of that.
impl PartialEq for Held {
	fn eq(&self, other: &Self) -> bool {
		(&self.id, &self.head, &self.body) == (&other.id, &other.head, &other.body)
	}
}

impl Walk {
	// The tag a file with no ID3v2 tag gains: v2.4, with 1024 bytes of
	// padding.
	fn new() -> Self {
		Self {
			version: 4,
			revision: 0,
			flags: 0,
			lead: 0,
			end: 0,
			frames: Vec::new(),
			padding: 1024,
		}
	}

	// The header flags the tag's version defines. ID3v2.2.0 §3.1, ID3v2
	// header, has two, ID3v2.3 §3.1 has three, and ID3v2.4.0-structure §3.1
	// has four.
	fn known(&self) -> u8 {
		match self.version {
			2 => 0xc0,
			3 => 0xe0,
			_ => 0xf0,
		}
	}

	// The header flags a save keeps: bit 5, the experimental indicator of
	// ID3v2.3 §3.1, and bit 4, the footer of ID3v2.4.0-structure §3.1. A
	// saved tag is never unsynchronised as a whole and has no extended
	// header, so bits 7 and 6 go.
	fn kept(&self) -> u8 {
		self.known() & 0x30
	}

	// The date of a v2.2 tag, and how many of `TYE`, `TDA`, and `TIM` it
	// takes, in that order. ID3v2.2.0 §4.2.1: `TYE` is a year of four
	// digits, `TDA` a day and a month as DDMM, and `TIM` an hour and a
	// minute as HHMM. A day needs a year in front of it, and a time needs a
	// day, as in the timestamps the other fields show. The last frame of an
	// ID counts, as with the reader.
	fn date(&self) -> (String, usize) {
		let held = |id: &str| {
			let frame = self.frames.iter().rev().find(|frame| frame.id == id)?;
			text(&frame.body)
		};
		let digits = |text: &String| text.len() == 4 && text.bytes().all(|b| b.is_ascii_digit());
		let ids = Field::Date.ids(2);
		let (mut date, mut taken) = (held(ids[0]).unwrap_or_default(), 1);
		if digits(&date)
			&& let Some(day) = held(ids[1]).filter(digits)
		{
			date += &format!("-{}-{}", &day[2..], &day[..2]);
			taken = 2;
			if let Some(time) = held(ids[2]).filter(digits) {
				date += &format!("T{}:{}", &time[..2], &time[2..]);
				taken = 3;
			}
		}
		(date, taken)
	}

	// A row for each date frame of a v2.2 tag that the date doesn't show:
	// `TRD`, and a `TDA` or a `TIM` the date has no use for. The reader
	// never gets these frames, so their rows come from the walk.
	fn undated(&self) -> Vec<Row> {
		let left = &Field::Date.ids(2)[self.date().1..];
		let left = |frame: &&Held| self.version == 2 && left.contains(&&frame.id[..]);
		let row = |frame: &Held| Row {
			name: frame.id.clone(),
			text: match text(&frame.body) {
				Some(text) => line(&text),
				None => format!("{} bytes", frame.body.len()),
			},
		};
		self.frames.iter().filter(left).map(row).collect()
	}

	// What the reader gets in place of this tag and the $00 bytes in front of
	// it: the tag as a save would write it, and then those bytes. So the
	// reader reads a tag whose sizes or padding it would trip on. It never
	// gets the date frames of a v2.2 tag. It takes `TRD` for a timestamp,
	// which fails its read of the whole file, and it has no `TDA` or `TIM`.
	// `head` holds the bytes the tag was walked in, from their start to the
	// tag's end. `None` is a tag that is already in that form, which the
	// reader gets as it is.
	fn fed(&self, head: &[u8]) -> Option<Vec<u8>> {
		let dated = Field::Date.ids(2);
		let hidden = |frame: &&Held| self.version == 2 && dated.contains(&&frame.id[..]);
		let frames: Vec<_> = self.frames.iter().filter(|frame| !hidden(frame)).collect();
		let tag = self.tag(&frames)?;
		let same = self.lead == 0 && head[..self.end] == tag;
		(!same).then(|| [&tag[..], &head[..self.lead]].concat())
	}

	// The tag's bytes with `frames` in it: the header, the frames, the
	// padding as $00 bytes, and the footer when the tag had one. A tag with
	// no frame is no bytes, because ID3v2.3 §3.3, ID3v2 frame overview,
	// wants a frame at least in a tag. `None` is a tag too large for its
	// size field. ID3v2.4.0-structure §3.4, ID3v2 footer: the footer is the
	// header again behind "3DI".
	fn tag(&self, frames: &[&Held]) -> Option<Vec<u8>> {
		if frames.is_empty() {
			return Some(Vec::new());
		}
		let sizes = frames
			.iter()
			.map(|frame| frame.head.len() + frame.body.len());
		let size = synchsafe(sizes.sum::<usize>() + self.padding)?;
		let flags = self.flags & self.kept();
		let header = [&[self.version, self.revision, flags][..], &size].concat();
		let mut tag = [b"ID3", &header[..]].concat();
		for frame in frames {
			tag.extend_from_slice(&frame.head);
			tag.extend_from_slice(&frame.body);
		}
		tag.resize(tag.len() + self.padding, 0);
		if self.version == 4 && flags & 0x10 != 0 {
			tag.extend_from_slice(b"3DI");
			tag.extend_from_slice(&header);
		}
		Some(tag)
	}

	// Whether the reader has a form of its own for `frame`. It reads a tag
	// that holds this frame alone, so the answer is the same wherever the
	// frame sits in the file's tag. The $00 bytes behind the tag keep the
	// reader's search for other tags at a file's end out of the frame. A
	// frame the reader gives as bytes, or skips, has no form. One it fails
	// on counts as having one, so a save keeps it.
	fn parsed(&self, frame: &Held) -> bool {
		let Some(tag) = self.tag(&[frame]) else {
			return true;
		};
		let alone = [&tag[..], &[0; 256]].concat();
		let options = ParseOptions::new().read_properties(false);
		let formed = |frame: &Frame| !matches!(frame, Frame::Binary(_));
		MpegFile::read_from(&mut Cursor::new(alone), options).map_or(true, |file| {
			file.id3v2().is_some_and(|tag| tag.iter().any(formed))
		})
	}

	// The tag a save writes: this one with a fresh frame for each of
	// `writes`, at the start of the file. Every other frame stays as it is
	// and where it is, but one: ID3v2.3 §3.3.1 and ID3v2.4.0-structure
	// §4.1.1, Frame status flags, say to discard a frame that is unknown and
	// has its tag alter preservation flag set when the tag is altered. A
	// frame of one of the ten fields is known whatever the reader makes of
	// it, and so is any other frame the reader has a form for. A frame
	// marked `inner` may be no frame at all, and a save that discarded it
	// would cut its bytes out of the frame around it. So it stays, and an
	// edit of its field is refused. `tag` is the reader's view of this tag.
	// The new tag's bytes come back with it.
	fn edit(
		mut self,
		writes: &[(Field, String)],
		tag: Option<&Id3v2Tag>,
	) -> Result<(Self, Vec<u8>)> {
		let version = self.version;
		let named = |id: &str| {
			Field::ALL
				.iter()
				.any(|field| field.ids(version).contains(&id))
		};
		let mut frames = std::mem::take(&mut self.frames);
		frames.retain(|frame| {
			let known = named(&frame.id) || frame.inner || self.parsed(frame);
			status(version, frame) & 0x80 == 0 || known
		});
		for (field, text) in writes {
			// A fresh frame takes the place of the field's first frame when
			// the reader shows the field. Otherwise it goes in front of the
			// others, because the reader loses its place behind a frame such
			// as a URL with bytes after its $00, and finds no frame behind
			// it. A frame left there would not read back. The date of a v2.2
			// tag is read from the walk, which finds it anywhere.
			let old = spots(version, &frames, *field, tag);
			// ID3v2.4.0-structure §4, ID3v2 frame overview: a frame's size
			// counts its body. A fresh frame in the place of one marked
			// `inner` would change the length of the frame around it, whose
			// size stays as it is.
			ensure!(old.iter().all(|at| !frames[*at].inner), FRAME_INSIDE);
			let seen = (version, *field) == (2, Field::Date)
				|| tag.is_some_and(|tag| !value(tag, *field).text.is_empty());
			let at = old.first().copied().filter(|_| seen).unwrap_or(0);
			let ids = field.ids(version);
			let new = match field {
				_ if text.is_empty() => Some(Vec::new()),
				// A comment keeps its language, and a new one has `XXX`,
				// which ID3v2.4.0-structure §4, ID3v2 frame overview, gives a
				// text whose language isn't known. The description is empty.
				Field::Comment => {
					let body = old.first().and_then(|at| plain(version, &frames[*at]));
					let language = body.as_ref().and_then(|body| body.get(1..4));
					let (encoding, said) = encoded(version, text);
					let none = encoded(version, "").1;
					let end: &[u8] = if encoding == 1 { &[0, 0] } else { &[0] };
					let body = [&[encoding], language.unwrap_or(b"XXX"), &none, end, &said];
					written(version, ids[0], body.concat()).map(|frame| vec![frame])
				}
				// ID3v2.3 §4.2.1 and ID3v2.2.0 §4.2.1 hold a year, then a day
				// and a month, then an hour and a minute. A date those three
				// can't hold in full, such as a year and a month, loses its
				// end here, and the copy's check then refuses the save.
				Field::Date if version < 4 => {
					let stamp = timestamp(text);
					let stamp = stamp.ok_or_else(|| anyhow!("{}: {DATE}", field.label()))?;
					let pair = |a: Option<u8>, b: Option<u8>| Some(format!("{:02}{:02}", a?, b?));
					let day = pair(stamp.day, stamp.month);
					let time = day.as_ref().and(pair(stamp.hour, stamp.minute));
					let parts = [Some(format!("{:04}", stamp.year)), day, time];
					let parts = ids.iter().zip(parts.into_iter().flatten());
					parts
						.map(|(id, text)| lettered(version, id, &text))
						.collect()
				}
				_ => lettered(version, ids[0], text).map(|frame| vec![frame]),
			};
			let new = new.ok_or_else(|| anyhow!(TOO_LARGE))?;
			for spot in old.into_iter().rev() {
				frames.remove(spot);
			}
			frames.splice(at..at, new);
		}
		self.frames = frames;
		self.flags &= self.kept();
		self.lead = 0;
		// ID3v2.4.0-structure §3.3, Padding: a tag with a footer must not
		// have any padding.
		if version == 4 && self.flags & 0x10 != 0 {
			self.padding = 0;
		}
		let frames: Vec<_> = self.frames.iter().collect();
		let tag = self.tag(&frames).ok_or_else(|| anyhow!(TOO_LARGE))?;
		self.end = tag.len();
		Ok((self, tag))
	}
}

// A frame's status flags in the layout of ID3v2.3 §3.3.1, Frame header
// flags: %abc00000, where a says to discard an unknown frame when the
// tag is altered and c says the frame is read only.
// ID3v2.4.0-structure §4.1, Frame header flags, has the same three one
// bit lower, %0abc0000. ID3v2.2.0 §3.2, ID3v2 frames overview, gives a
// frame no flags.
fn status(version: u8, frame: &Held) -> u8 {
	match version {
		2 => 0,
		3 => frame.head[8],
		_ => frame.head[8] << 1,
	}
}

// A frame's body without the frame's own unsynchronisation. `None` is a
// body under another format flag, which this can't read. ID3v2.3 §3.3.1
// has compression, encryption, and a group byte in bits 7 to 5.
// ID3v2.4.0-structure §4.1.2, Frame format flags, has those in bits 6,
// 3, and 2, unsynchronisation in bit 1, and a data length indicator in
// bit 0.
fn plain(version: u8, frame: &Held) -> Option<Cow<'_, [u8]>> {
	let form = match version {
		2 => 0,
		3 => frame.head[9] & 0xe0,
		_ => frame.head[9] & 0x4f,
	};
	match form {
		0 => Some(frame.body[..].into()),
		0x02 => Some(synced(&frame.body).into()),
		_ => None,
	}
}

// Where the frames of `field` sit in the frames of a tag of `version`. `tag`
// is the reader's view of that tag. The comment is the comment the reader
// shows, which is its first with an empty description. ID3v2.3 §4.11,
// Comments, allows one comment to a language and a description. The reader
// keeps one frame of a set that repeats both and puts it behind the frames
// it read before, so its first comment need not be the tag's first. Every
// frame with an empty description in the shown comment's language counts as
// the comment. When the reader shows none, the language is that of the
// tag's first such frame. A comment with an empty description in another
// language is no part of the field. An edit leaves it, and it is the comment
// once a clear has removed the frames the reader showed in front of it.
fn spots(version: u8, frames: &[Held], field: Field, tag: Option<&Id3v2Tag>) -> Vec<usize> {
	let ids = field.ids(version);
	let named = frames.iter().enumerate();
	let named = named.filter(|(_, frame)| ids.contains(&&frame.id[..]));
	if field != Field::Comment {
		return named.map(|(at, _)| at).collect();
	}
	let found = named.filter_map(|(at, frame)| Some((at, bare(version, frame)?)));
	let found: Vec<_> = found.collect();
	let shown = tag.and_then(|tag| comments(tag).next());
	let first = found.first().map(|(_, language)| *language);
	let shown = shown.map(|shown| shown.language).or(first);
	let same = found
		.iter()
		.filter(|(_, language)| Some(*language) == shown);
	same.map(|(at, _)| *at).collect()
}

// The language of a comment frame whose description is empty. The body is an
// encoding byte, a language of three bytes, a description that a terminator
// ends, and the text. `None` is any other frame.
fn bare(version: u8, frame: &Held) -> Option<[u8; 3]> {
	let body = plain(version, frame)?;
	let [encoding, a, b, c, rest @ ..] = &body[..] else {
		return None;
	};
	let (about, _) = split(*encoding, rest)?;
	let none = decode(*encoding, about, None)?.is_empty();
	none.then_some([*a, *b, *c])
}

// A fresh frame of a tag of `version`, with no flag set. ID3v2.2.0 §3.2,
// ID3v2 frames overview: a three character ID and a three byte size.
// ID3v2.3 §3.3, ID3v2 frame overview: a four character ID, a four byte
// size, and two flag bytes. ID3v2.4.0-structure §4, ID3v2 frame overview,
// makes the size synchsafe. `None` is a body too large for the size.
fn written(version: u8, id: &str, body: Vec<u8>) -> Option<Held> {
	let size = u32::try_from(body.len()).ok()?.to_be_bytes();
	let head = match version {
		2 if size[0] == 0 => [id.as_bytes(), &size[1..]].concat(),
		2 => return None,
		3 => [id.as_bytes(), &size, &[0, 0]].concat(),
		_ => [id.as_bytes(), &synchsafe(body.len())?, &[0, 0]].concat(),
	};
	Some(Held {
		id: id.into(),
		head,
		body,
		inner: false,
	})
}

// A fresh text frame. ID3v2.3 §4.2, Text information frames: the body is an
// encoding byte and the text.
fn lettered(version: u8, id: &str, text: &str) -> Option<Held> {
	let (encoding, text) = encoded(version, text);
	written(version, id, [&[encoding][..], &text].concat())
}

// The encoding byte for a text in a tag of `version`, and the text in that
// encoding. ID3v2.3 §3.3, ID3v2 frame overview, has numeric strings in
// ISO-8859-1 always, so text that is all ASCII is $00, ISO-8859-1. ID3v2.3
// and ID3v2.2.0 §3.2 have one more encoding, $01, which is Unicode in 16
// bit units, and ID3v2.3 wants a byte order mark in front of each such
// string. ID3v2.4.0-structure §4 adds $03, UTF-8.
fn encoded(version: u8, text: &str) -> (u8, Vec<u8>) {
	match (text.is_ascii(), version) {
		(true, _) => (0, text.into()),
		(false, 4) => (3, text.into()),
		(false, _) => {
			let units = text.encode_utf16().flat_map(u16::to_le_bytes);
			(1, [0xff, 0xfe].into_iter().chain(units).collect())
		}
	}
}

// ID3v2.4.0-structure §6.2, Synchsafe integers. Seven bits to a byte, and
// the top bit of each byte is clear. `None` is a number past 28 bits.
fn synchsafe(n: usize) -> Option<[u8; 4]> {
	let bytes = [n >> 21, n >> 14, n >> 7, n].map(|bits| (bits & 0x7f) as u8);
	(n < 1 << 28).then_some(bytes)
}

// ID3v2.3 §5, The unsynchronisation scheme. A $00 byte was put in after
// each $FF byte, and this takes it out again. ID3v2.4.0-structure §6.1, The
// unsynchronisation scheme, is the same scheme for one frame's body.
fn synced(body: &[u8]) -> Vec<u8> {
	let plain = body.iter().enumerate();
	let plain = plain.filter(|(at, byte)| **byte != 0 || *at == 0 || body[at - 1] != 0xff);
	plain.map(|(_, byte)| *byte).collect()
}

// Walks the ID3v2 tag that starts `lead` bytes into `bytes`, without the tag
// reader, which drops frames as it reads and keeps no frame's bytes. `None`
// is a tag this can't walk.
fn walk(bytes: &[u8], lead: usize) -> Option<Walk> {
	let header = bytes.get(lead..lead + 10)?;
	let (version, revision, flags) = (header[3], header[4], header[5]);
	let (size, footer) = span(header)?;
	let end = lead + 10 + size + footer;
	bytes.get(..end)?;
	// With the footer's flag set and no footer there, the ten bytes belong
	// to the audio, so the tag isn't walked.
	if footer != 0 && !bytes[end - footer..].starts_with(b"3DI") {
		return None;
	}
	let body = &bytes[lead + 10..end - footer];
	// ID3v2.2.0 §3.1, ID3v2 header. Flag bit 6 of a v2.2 tag says its frames
	// are compressed, by a scheme the document never gave.
	if version == 2 && flags & 0x40 != 0 {
		return None;
	}
	// ID3v2.3 §5, The unsynchronisation scheme. Flag bit 7 says a $00 byte
	// was put in after each $FF byte of the whole tag, and the frame sizes
	// count the bytes without it. ID3v2.4.0-structure §4, ID3v2 frame
	// overview: a v2.4 frame's size counts the bytes as the file holds
	// them, so a v2.4 tag is walked as it is.
	let unsync = flags & 0x80 != 0;
	let body: Cow<[u8]> = match unsync && version < 4 {
		true => synced(body).into(),
		false => body.into(),
	};
	let mut rest = &body[..];
	// ID3v2.3 §3.2, ID3v2 extended header: its size is a plain number that
	// leaves its own four bytes out. ID3v2.4.0-structure §3.2, Extended
	// header: its size is synchsafe and counts the whole of it.
	if version > 2 && flags & 0x40 != 0 {
		let size = rest.get(..4)?;
		let skip = match version {
			3 => number(size).checked_add(4)?,
			_ => seven(size)?,
		};
		rest = rest.get(skip..)?;
	}
	// ID3v2.4.0-structure §3.1: flag bit 7 of a v2.4 tag says each of its
	// frames is unsynchronised, as a frame's own flag does.
	let own = unsync && version == 4;
	// ID3v2.4.0-structure §4 has a frame's size as a synchsafe integer. Old
	// iTunes wrote a plain number there. One reading holds for the whole
	// tag, so the frames are walked both ways. Sizes under 128 read the same
	// both ways. Where the two walks differ, a walk counts only when nothing
	// but $00 follows its last frame. The synchsafe walk is the document's,
	// so it is taken first. A save writes each size with the bytes the file
	// holds, and $00 bytes where the walk found them. The plain walk is the
	// longer one, and taking it by mistake would fold the frames behind a
	// frame into that frame's body. So `frames` gives a plain walk only for
	// a tag that reads no other way, and a tag that neither walk proves is
	// not walked.
	//
	// The synchsafe walk taken by mistake can still cost a frame its bytes.
	// A plain walk without the check in `frames` is the tag's other
	// reading, when it walks the tag at all. ID3v2.4.0-structure §3.3,
	// Padding, forbids padding in a tag with a footer, and a save writes
	// none. So where the walks differ, a tag with a footer is not walked
	// when $00 bytes follow the synchsafe walk's last frame and the tag has
	// that other reading. By it those bytes may be the end of a frame, and a
	// save would cut them off. A tag with no other reading stands, and so
	// does one that only the plain walk reads. Their $00 bytes are padding
	// by the one reading there is, and a save that drops them cuts no
	// frame.
	//
	// An edit can cost one too. §4, ID3v2 frame overview, has one size for a
	// frame. When the other reading ends at the byte the synchsafe walk
	// ends at, the tag walks whole both ways, and the synchsafe walk may
	// have taken the last bytes of a longer frame for frames. A fresh frame
	// in the place of one would change that frame's length, whose plain
	// size stays as it is. A tag vibez wrote can walk both ways too, so the
	// tag is walked, and `nest` tells `edit` which frames to leave alone.
	let plain = frames(rest, version, own, false, false);
	let (frames, padding) = match version {
		4 => {
			let zeros = |walk: &(Vec<Held>, &[u8])| walk.1.iter().all(|byte| *byte == 0);
			match (frames(rest, version, own, true, false), plain) {
				(Some(safe), Some(plain)) if safe.0 == plain.0 => Some(safe),
				(safe, plain) => match safe.filter(zeros) {
					Some(mut safe) => match frames(rest, version, own, false, true) {
						Some(_) if footer != 0 && !safe.1.is_empty() => None,
						Some(loose) if loose.1.len() == safe.1.len() => {
							nest(&mut safe.0, &loose.0);
							Some(safe)
						}
						_ => Some(safe),
					},
					None => plain.filter(zeros),
				},
			}
		}
		_ => plain,
	}
	.filter(|(_, rest)| spare(rest, version, bytes.get(end - footer)))?;
	Some(Walk {
		version,
		revision,
		flags,
		lead,
		end,
		frames,
		padding: padding.len(),
	})
}

// Marks each frame of `safe` that starts inside a frame of `loose`. The two
// are the synchsafe walk and the plain walk of one v2.4 tag, and they end at
// the same byte. By the plain reading no frame starts where a marked frame
// does, and its bytes belong to the frame around them.
fn nest(safe: &mut [Held], loose: &[Held]) {
	let starts = |frames: &[Held]| {
		let sizes = frames
			.iter()
			.map(|frame| frame.head.len() + frame.body.len());
		let starts = sizes.scan(0, |at, size| Some(std::mem::replace(at, *at + size)));
		starts.collect::<Vec<_>>()
	};
	let (whole, held) = (starts(loose), starts(safe));
	for (frame, at) in safe.iter_mut().zip(held) {
		frame.inner = whole.binary_search(&at).is_err();
	}
}

// The size that the header of an ID3v2 tag gives for what follows it, and
// the length of the tag's footer. `None` is no header of a tag `walk` takes.
//
// ID3v2.3 §3.1, ID3v2 header, and ID3v2.4.0-structure §3.1, ID3v2 header.
// It is "ID3", the version in two bytes, a flags byte, and the size of what
// follows as a synchsafe integer. ID3v2.2.0 §3.1 has the same ten bytes.
// ID3v2.4.0-structure §3.4, ID3v2 footer. Flag bit 4 says ten more bytes
// follow the tag, and they start with "3DI".
fn span(header: &[u8]) -> Option<(usize, usize)> {
	let (version, flags) = (*header.get(3)?, *header.get(5)?);
	if !header.starts_with(b"ID3") || !(2..=4).contains(&version) {
		return None;
	}
	let size = seven(header.get(6..10)?)?;
	let footer = version == 4 && flags & 0x10 != 0;
	Some((size, if footer { 10 } else { 0 }))
}

// A synchsafe integer's value, or `None` when a byte has its top bit set.
fn seven(bytes: &[u8]) -> Option<usize> {
	let safe = bytes.iter().all(|byte| *byte < 0x80);
	safe.then(|| bytes.iter().fold(0, |n, byte| n << 7 | usize::from(*byte)))
}

// The frames at the start of `rest`, in a tag of `version`, and the bytes
// behind them, which are empty or start with $00. `own` says each frame is
// unsynchronised, and `safe` that a size is a synchsafe integer. `loose`
// leaves out the check of a plain size that reads two ways. `None` is a tag
// this can't walk.
//
// ID3v2.3 §3.3, ID3v2 frame overview: a frame's header is a four character
// ID, a four byte size, and two flag bytes. ID3v2.2.0 §3.2, ID3v2 frames
// overview: a three character ID and a three byte size. Both want an ID of
// A to Z and 0 to 9, and programs write others, so any printable ASCII
// character passes. The frames end at the tag's end or at a $00 byte.
// Anything else there is no frame and no padding: an ID with another byte
// in it, a size that runs past the tag, or the start of a header the tag's
// end cuts off. A tag whose size is wrong looks like that, and a save of it
// would write $00 over a frame.
fn frames(
	mut rest: &[u8],
	version: u8,
	own: bool,
	safe: bool,
	loose: bool,
) -> Option<(Vec<Held>, &[u8])> {
	let (name, head) = if version == 2 { (3, 6) } else { (4, 10) };
	let mut frames = Vec::new();
	while rest.first().is_some_and(|byte| *byte != 0) {
		let (id, sized) = rest.get(..2 * name)?.split_at(name);
		if !printable(id) {
			return None;
		}
		let size = match safe {
			true => seven(sized)?,
			false => number(sized),
		};
		let body = rest.get(head..)?.get(..size)?;
		// A plain size that is a synchsafe integer too reads two ways, and
		// the plain number is the larger. ID3v2.4.0-structure §3.3,
		// Padding, allows nothing between two frames, so what follows a
		// frame is a frame, padding, or the tag's end. The plain reading is
		// the right one only when neither a $00 byte nor a frame is where
		// the shorter frame would end. Otherwise a frame may start there,
		// and this reading would take it into the body. A frame there is
		// any four bytes and a size that fits. §4, ID3v2 frame overview,
		// makes an ID of A to Z and 0 to 9, and a frame with another ID
		// breaks the synchsafe reading without proving this one.
		let short = seven(sized).filter(|short| !safe && !loose && version == 4 && *short < size);
		let ends = |short| body[short] == 0 || framed(&rest[head + short..], version, true);
		if short.is_some_and(ends) {
			return None;
		}
		let mut header = rest[..head].to_vec();
		if version == 4 {
			header[4..8].copy_from_slice(&synchsafe(size)?);
			header[9] |= if own { 0x02 } else { 0 };
		}
		frames.push(Held {
			id: String::from_utf8_lossy(id).into_owned(),
			head: header,
			body: body.to_vec(),
			inner: false,
		});
		rest = &rest[head + size..];
	}
	Some((frames, rest))
}

// Whether `rest`, the bytes behind the last frame of a tag of `version`, can
// be its padding. `next` is the byte that follows them in the file.
// ID3v2.4.0-structure §3.3, Padding, has padding as $00 bytes, and programs
// leave other bytes behind the first. They count as padding only while they
// can be neither a frame nor audio, because a save writes $00 over them.
// Audio is the sync of ID3v2.3 §5, The unsynchronisation scheme: a $FF byte
// and a byte with its top three bits set. A tag whose size takes in the
// start of the audio holds one. When the size is one byte too large, the
// $FF is the last byte here and the other byte is `next`.
fn spare(rest: &[u8], version: u8, next: Option<&u8>) -> bool {
	let sync = |(byte, next): (&u8, &u8)| *byte == 0xff && *next >= 0xe0;
	let audio = rest.iter().zip(rest.iter().skip(1).chain(next)).any(sync);
	!audio && !(0..rest.len()).any(|at| framed(&rest[at..], version, false))
}

// Whether `rest` starts with what reads as a frame of a tag of `version`: an
// ID and a size that fits what follows its header, by either reading of a
// v2.4 size. `odd` takes any bytes for the ID.
fn framed(rest: &[u8], version: u8, odd: bool) -> bool {
	let (name, head) = if version == 2 { (3, 6) } else { (4, 10) };
	let Some(header) = rest.get(..head) else {
		return false;
	};
	let (id, sized) = header[..2 * name].split_at(name);
	let size = seven(sized).filter(|_| version == 4);
	(odd || printable(id)) && size.unwrap_or_else(|| number(sized)) <= rest.len() - head
}

// A number of eight bits to a byte, high byte first.
fn number(bytes: &[u8]) -> usize {
	bytes.iter().fold(0, |n, byte| n << 8 | usize::from(*byte))
}

// Whether each byte of a frame's ID is a printable ASCII character.
fn printable(id: &[u8]) -> bool {
	id.iter().all(|byte| (0x21..=0x7e).contains(byte))
}

// The text of a text frame's body, which is an encoding byte and then the
// text. `None` is a body that is no such text.
fn text(body: &[u8]) -> Option<String> {
	let (encoding, rest) = body.split_first()?;
	decode(*encoding, rest, None)
}

// The byte order of a UTF-16 string, as a reader of one of its units.
type Order = fn([u8; 2]) -> u16;

// The byte order that the mark in front of a UTF-16 string names.
fn mark(text: &[u8]) -> Option<Order> {
	match text {
		[0xff, 0xfe, ..] => Some(u16::from_le_bytes),
		[0xfe, 0xff, ..] => Some(u16::from_be_bytes),
		_ => None,
	}
}

// ID3v2.4.0-structure §4, ID3v2 frame overview. A string in one of the four
// encodings: $00 is ISO-8859-1, $01 is UTF-16 with a byte order mark, $02 is
// UTF-16BE, and $03 is UTF-8. A $01 string with no mark is read in `order`,
// and without one only an empty string decodes. $00 separates the values of
// a text, and each value of a $01 text may start with a mark of its own.
// Many programs end a text with $00, and the reader drops that, so null
// characters at the end are no part of the text. `None` is bytes that are no
// such string.
fn decode(encoding: u8, rest: &[u8], order: Option<Order>) -> Option<String> {
	let wide = |unit: Order| {
		let (pairs, []) = rest.as_chunks::<2>() else {
			return None;
		};
		let units: Vec<u16> = pairs.iter().map(|pair| unit(*pair)).collect();
		String::from_utf16(&units).ok()
	};
	let text = match (encoding, mark(rest).or(order)) {
		(0, _) => rest.iter().map(|byte| char::from(*byte)).collect(),
		(1, Some(unit)) => wide(unit)?,
		(1, None) if rest.is_empty() => String::new(),
		(2, _) => wide(u16::from_be_bytes)?,
		(3, _) => String::from_utf8(rest.to_vec()).ok()?,
		_ => return None,
	};
	let mut start = true;
	let unmarked = |c: &char| {
		let mark = encoding == 1 && start && *c == '\u{feff}';
		start = *c == '\0';
		!mark
	};
	let text: String = text.chars().filter(unmarked).collect();
	Some(text.trim_end_matches('\0').into())
}

// ID3v2.4.0-structure §4, ID3v2 frame overview. A terminated string ends
// with $00 in ISO-8859-1 and UTF-8, and with $00 00 in the two UTF-16
// encodings. This gives the string without its terminator, and what follows
// the terminator. `None` is bytes with no terminator, or an encoding the
// document doesn't have.
fn split(encoding: u8, rest: &[u8]) -> Option<(&[u8], &[u8])> {
	let (at, wide) = match encoding {
		0 | 3 => (rest.iter().position(|byte| *byte == 0)?, 1),
		1 | 2 => {
			let pairs = rest.as_chunks::<2>().0;
			(pairs.iter().position(|pair| *pair == [0, 0])? * 2, 2)
		}
		_ => return None,
	};
	Some((&rest[..at], &rest[at + wide..]))
}

// Text as one line of a screen.
pub(super) fn line(text: &str) -> String {
	text.replace('\0', " / ").replace(['\n', '\r'], " ")
}

// A picture's row: its type and its size, without its bytes.
fn size(picture: &Picture) -> String {
	let mime = picture.mime_type().map_or("", |mime| mime.as_str());
	format!("{mime}, {} bytes", picture.data().len())
}

// A text as one of the ten fields shows it. A field with several values or a
// line break can't be edited, because an edit would flatten it.
fn shown(text: &str) -> Value {
	// ID3v2.4.0-frames §4.2, Text information frames. A text frame's values
	// are separated by $00.
	let locked = if text.contains('\0') {
		Some(SEVERAL)
	} else if text.contains(['\n', '\r']) {
		Some(LINE_BREAK)
	} else {
		None
	};
	Value {
		text: line(text),
		locked,
	}
}

// One of the ten fields as the reader's tag holds it.
fn value(tag: &Id3v2Tag, field: Field) -> Value {
	let id = FrameId::Valid(Cow::Borrowed(field.id()));
	let text: Cow<str> = match (field, tag.get(&id)) {
		(Field::Comment, _) => {
			let shown = comments(tag).next();
			shown.map_or("".into(), |shown| shown.content.as_ref().into())
		}
		(Field::Genre, _) => genres(tag).join("\0").into(),
		(_, Some(Frame::Text(f))) => f.value.as_ref().into(),
		(_, Some(Frame::Timestamp(f))) => f.timestamp.to_string().into(),
		_ => "".into(),
	};
	shown(&text)
}

// The genres of the reader's tag by their names, so `(17)` is `Rock`.
// ID3v2.3 §4.2.1, Text information frames - details, has a reference as a
// number from the list of Appendix A, and the reader names one from its own
// list. A name the reader gives that is no part of the frame's text is such
// a name, so it is changed for Appendix A's. A name the frame holds as text
// stays as it is.
fn genres(tag: &Id3v2Tag) -> Vec<String> {
	let id = FrameId::Valid(Cow::Borrowed(Field::Genre.id()));
	let Some(Frame::Text(f)) = tag.get(&id) else {
		return Vec::new();
	};
	let held = f.value.as_bytes().as_ptr_range();
	let name = |name: &str| match held.contains(&name.as_ptr()) {
		true => name.into(),
		false => spec(name.into()),
	};
	tag.genres().into_iter().flatten().map(name).collect()
}

// The comment frames with an empty description, in the reader's order. The
// comment is the first. A tag can hold more of them, one to a language.
fn comments(tag: &Id3v2Tag) -> impl Iterator<Item = &CommentFrame<'static>> {
	tag.iter().filter_map(|frame| match frame {
		Frame::Comment(f) if f.description.is_empty() => Some(f),
		_ => None,
	})
}

// Every frame that is not one of the ten fields, in the tag's order.
fn rows(tag: &Id3v2Tag) -> Vec<Row> {
	let comment = comments(tag).next();
	let field = |frame: &Frame<'static>| {
		let named = Field::ALL.iter().any(|field| field.id() == frame.id_str());
		match frame {
			Frame::Comment(f) => comment.is_some_and(|first| std::ptr::eq(first, f)),
			Frame::Text(_) | Frame::Timestamp(_) => named,
			_ => false,
		}
	};
	let row = |frame: &Frame| Row {
		name: frame.id_str().to_string(),
		text: match frame {
			Frame::Text(f) => line(&f.value),
			Frame::Timestamp(f) => f.timestamp.to_string(),
			Frame::UserText(f) => line(&format!("{}: {}", f.description, f.content)),
			Frame::Url(f) => line(f.url()),
			Frame::UserUrl(f) => line(&format!("{}: {}", f.description, f.content)),
			Frame::Comment(f) => line(&told(f.language, &f.description, &f.content)),
			Frame::UnsynchronizedText(f) => line(&told(f.language, &f.description, &f.content)),
			Frame::Picture(f) => size(&f.picture),
			Frame::KeyValue(f) => {
				let pair = |(key, value): &(Cow<str>, Cow<str>)| format!("{key}: {value}");
				line(
					&f.key_value_pairs
						.iter()
						.map(pair)
						.collect::<Vec<_>>()
						.join(", "),
				)
			}
			Frame::Popularimeter(f) => line(&f.email),
			Frame::UniqueFileIdentifier(f) => line(&f.owner),
			Frame::Private(f) => line(&f.owner),
			Frame::Binary(f) => format!("{} bytes", f.data.len()),
			_ => String::new(),
		},
	};
	tag.iter().filter(|frame| !field(frame)).map(row).collect()
}

// A comment or a lyrics frame as one line: its language, its description
// when it has one, and its text.
fn told(language: [u8; 3], description: &str, content: &str) -> String {
	let language = String::from_utf8_lossy(&language);
	match description {
		"" => format!("{language}: {content}"),
		_ => format!("{language} {description}: {content}"),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn copy_denied() {
		// No test can make the copy of a file that another user owns, so the
		// choice of the reason is checked here.
		let err = denied(io::ErrorKind::PermissionDenied.into());
		assert_eq!(format!("{err:#}"), COPY_DENIED);
		assert!(err.downcast_ref::<io::Error>().is_none());
		// Any other failure is still the system's error, and `save` puts
		// "not saved, " in front of its text.
		let err = denied(io::ErrorKind::NotFound.into());
		let kind = err.downcast_ref::<io::Error>().map(io::Error::kind);
		assert_eq!(kind, Some(io::ErrorKind::NotFound));
	}
}
