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
	fs::{self, OpenOptions},
	io::{Cursor, Read, Seek, SeekFrom, Write},
	ops::Range,
	path::{Path, PathBuf},
	time::Duration,
};

use anyhow::{Result, anyhow, bail, ensure};
use lofty::{
	TextEncoding,
	config::{ParseOptions, ParsingMode, WriteOptions},
	file::{AudioFile, FileType, TaggedFile, TaggedFileExt},
	id3::{
		v1::GENRES,
		v2::{
			CommentFrame, Frame, FrameId, Id3v2Tag, TextInformationFrame, TimestampFrame,
			upgrade_v2, upgrade_v3,
		},
	},
	mpeg::MpegFile,
	picture::Picture,
	probe::Probe,
	tag::{Accessor, ItemKey, TagExt, items::Timestamp},
};

/// Why a file that is not an mp3 can't be edited. An alert has a file reason
/// in front of the file's name, as `<reason>: <file name>`. An error of
/// [`save`] has the name first.
pub const NOT_MP3: &str = "read-only, vibez edits mp3 tags only";
/// Why a file whose tags can't be read can't be edited.
pub const UNREADABLE: &str = "read-only, vibez can't read the file's tags";
/// Why a path with no file at it can't be edited.
pub const NO_FILE: &str = "read-only, no file";
/// Why a file with a second ID3v2 tag behind its first can't be edited.
pub const TWO_TAGS: &str = "read-only, the file holds two ID3v2 tags";
/// Why a tag can't be edited when a trial save of it fails, or gives a file
/// that can't be read.
pub const TRIAL_FAILED: &str = "read-only, a trial save of the tag failed";
/// Why a tag can't be edited when a trial save loses or changes a frame.
/// `<id>` stands for the frame's ID as the file holds it.
pub const FRAME_CHANGED: &str = "read-only, a save would lose or change the <id> frame";
/// Why a tag can't be edited when a trial save holds fewer frames than the
/// file.
pub const FRAME_DROPPED: &str =
	"read-only, the tag holds a repeated or empty frame a save would drop";
/// Why a file can't be edited when a trial save moves or cuts what follows
/// the tag.
pub const AUDIO_CHANGED: &str = "read-only, a save would change the file's audio";
/// Why a file that is locked, or that its owner can't write, can't be
/// edited. A read gives this reason, and a save gives [`FILE_LOCKED`].
pub const UNWRITABLE: &str = "read-only, the file is locked or has no write permission";
/// Why a save is refused when an edited field does not read back from the
/// copy as typed. `<label>` stands for the field's label.
pub const FIELD_NOT_SAVED: &str = "not saved, <label> did not read back as typed";
/// Why a save is refused when the copy lost or changed another frame.
pub const FRAME_NOT_SAVED: &str = "not saved, the copy lost or changed a frame";
/// Why a save is refused when the copy's audio is not the file's.
pub const AUDIO_NOT_SAVED: &str = "not saved, the copy's audio changed";
/// Why a save is refused when the file is locked, or when its owner can't
/// write it. The save makes no copy of such a file.
pub const FILE_LOCKED: &str = "not saved, the file is locked or read-only";
/// What the error of a failed save ends with when the copy can't be removed.
/// `<name>` stands for the copy's file name, and the system's reason follows.
pub const COPY_LEFT: &str = "the copy <name> is still there";
/// Why a field with several values can't be edited. Each field reason
/// follows the field's label, as `<label>: <reason>`.
pub const SEVERAL: &str = "read-only, the field holds several values";
/// Why a field with a line break can't be edited.
pub const LINE_BREAK: &str = "read-only, the field holds a line break";
/// Why a typed track or disc is refused. The text follows the field's label.
pub const NUMBER: &str = "takes a number, or a number/total";
/// Why a typed date is refused. The text follows the field's label.
pub const DATE: &str = "takes a date like 1999, 1999-06, or 1999-06-25";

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

	// ID3v2.4.0-frames §4.2, Text information frames, and §4.10, Comments.
	// The frame that holds the field. The reader gives the frames of an older
	// tag these names too. A tag can hold many `COMM` frames, and the comment
	// is the first one whose description is empty.
	fn id(self) -> &'static str {
		match self {
			Self::Title => "TIT2",
			Self::Artist => "TPE1",
			Self::Album => "TALB",
			Self::AlbumArtist => "TPE2",
			Self::Track => "TRCK",
			Self::Disc => "TPOS",
			Self::Date => "TDRC",
			Self::Genre => "TCON",
			Self::Composer => "TCOM",
			Self::Comment => "COMM",
		}
	}
}

/// One field's value as a screen shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Value {
	/// Several values are joined by ` / `, and a line break is a space.
	pub text: String,
	/// Why the field can't be edited, [`SEVERAL`] or [`LINE_BREAK`].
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
	/// Reads the full tags of the file at `path`. An mp3 gets a trial save in
	/// memory, and the file is read-only when the tag, or what follows it,
	/// would not come back the same. The trial copies the whole file in
	/// memory and writes nothing to disk. An mp3 that passes the trial is
	/// read-only too when it is locked or its owner can't write it.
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
				if let Some(tag) = mp3.file.id3v2() {
					tags.fields = Field::ALL.map(|field| value(tag, field));
					tags.rows = rows(tag);
				}
				// The lock is looked up here and not in `Source::read`, so a
				// save makes its own check and gives its own reason. A lock
				// set or lifted later shows at the next read.
				let shut = || fixed(path).then(|| UNWRITABLE.into());
				tags.locked = mp3.locked.or_else(shut);
			}
			Ok(Source::Other(file)) => {
				tags.generic(&file);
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
	// gives. That type loses data on a save, and nothing here saves it.
	fn generic(&mut self, file: &TaggedFile) {
		self.format = format!("{:?}", file.file_type()).to_lowercase();
		self.length = file.properties().duration();
		let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else {
			return;
		};
		let text = |key| line(tag.get_string(key).unwrap_or_default());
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
				Field::Genre => text(ItemKey::Genre),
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
/// and an empty value clears the field. The new tag goes into a copy beside
/// the file, and the copy replaces the file only once it reads back right,
/// so a save that fails leaves the file as it was. An error starts with the
/// file's name, or with the field's label when one value is refused, and its
/// kind says which of the two it is.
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
	let (bytes, mp3) = match Source::read(path) {
		Ok(Source::Mp3(bytes, mp3)) => (bytes, mp3),
		Ok(Source::Other(_)) => return Err(file(NOT_MP3)),
		Err(reason) => return Err(file(reason)),
	};
	if let Some(reason) = &mp3.locked {
		return Err(file(reason));
	}
	if fixed(path) {
		return Err(file(FILE_LOCKED));
	}
	// A file with no ID3v2 tag gains one of the writer's default version,
	// v2.4.
	let mut tag = mp3.file.id3v2().cloned().unwrap_or_default();
	for (field, text) in edits {
		if let Some(reason) = value(&tag, *field).locked {
			return Err(SaveError::Field(format!("{}: {reason}", field.label())));
		}
		set(&mut tag, *field, text).map_err(refused)?;
	}
	let mut tmp = path.as_os_str().to_owned();
	tmp.push(".vibez.tmp");
	let copy = Copy {
		tmp: Path::new(&tmp),
		bytes: &bytes,
		walk: mp3.walk.as_ref(),
		tag: &tag,
		old: mp3.file.id3v1().and_then(|_| bytes.last_chunk()),
	};
	copy.replace(path, edits)
		.map_err(|err| match fs::remove_file(&tmp) {
			// A copy that stays is as large as the file, so the error names it.
			Err(why) if copy.tmp.symlink_metadata().is_ok() => {
				let left = copy.tmp.file_name().unwrap_or(&tmp).to_string_lossy();
				let left = COPY_LEFT.replace("<name>", &left);
				file(&format!("{err:#}, and {left}: {why}"))
			}
			_ => file(&format!("{err:#}")),
		})
}

// Whether the file is one no save can replace. The copy takes the file's
// permission bits, and on macOS its flags. So nothing can write the copy of
// such a file, and nothing can remove the copy of a flagged one.
fn fixed(path: &Path) -> bool {
	let Ok(about) = fs::metadata(path) else {
		return false;
	};
	let bits = about.permissions();
	// The copy is the user's own file, so the owner's write bit decides.
	#[cfg(unix)]
	let open = std::os::unix::fs::PermissionsExt::mode(&bits) & 0o200 != 0;
	#[cfg(not(unix))]
	let open = !bits.readonly();
	// chflags(2), with the values from macOS's `sys/stat.h`. `UF_IMMUTABLE`,
	// $2, is the lock that Finder's Locked box sets, and a file with
	// `UF_APPEND`, $4, can only grow. `SF_IMMUTABLE`, $20000, and
	// `SF_APPEND`, $40000, are the same two flags as the superuser sets
	// them.
	#[cfg(target_os = "macos")]
	let open = open && std::os::macos::fs::MetadataExt::st_flags(&about) & 0x0006_0006 == 0;
	!open
}

// Puts a typed value into the tag. An empty value takes the field's frame
// out. The new frame is UTF-8, which a v2.3 save writes as UTF-16.
fn set(tag: &mut Id3v2Tag, field: Field, text: &str) -> Result<()> {
	if field == Field::Comment {
		// The reader's own comment setter removes every other comment with
		// an empty description, so the one frame is edited here.
		let mut found = false;
		tag.retain_mut(|frame| match frame {
			Frame::Comment(f) if f.description.is_empty() && !found => {
				found = true;
				f.encoding = TextEncoding::UTF8;
				f.content = text.to_string().into();
				!text.is_empty()
			}
			_ => true,
		});
		if !found && !text.is_empty() {
			// ID3v2.4.0-structure §4, ID3v2 frame overview. `XXX` is the
			// language of a text whose language isn't known.
			let new = CommentFrame::new(TextEncoding::UTF8, *b"XXX", "", text.to_string());
			tag.insert(Frame::Comment(new));
		}
		return Ok(());
	}
	tag.retain(|frame| frame.id_str() != field.id());
	if text.is_empty() {
		return Ok(());
	}
	let id = FrameId::Valid(Cow::Borrowed(field.id()));
	// The date goes in as a timestamp frame. The reader's own date setter
	// writes a text frame, and a v2.3 save writes no date from that.
	tag.insert(match field {
		Field::Date => {
			let stamp = timestamp(text).ok_or_else(|| anyhow!("{}: {DATE}", field.label()))?;
			Frame::Timestamp(TimestampFrame::new(id, TextEncoding::UTF8, stamp))
		}
		_ => Frame::Text(TextInformationFrame::new(
			id,
			TextEncoding::UTF8,
			text.to_string(),
		)),
	});
	Ok(())
}

// The bytes of the ID3v1 tag `old` that hold `field`. No numbered document
// holds the layout, so it is the tag reader's, from its `id3/v1/read.rs`:
// "TAG", a title, an artist, and an album of 30 bytes each, a year of 4, a
// comment of 30, and a genre byte. When the comment's 29th byte is $00 and
// its 30th is not, the 30th is a track and the comment is 28 bytes. A tag
// whose comment runs into its 29th byte has no byte for a track.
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
// bytes of its own field, and every other byte stays as it is. The tag
// writer is not used for this tag, because it writes every field anew.
fn set_old(mut old: [u8; 128], edits: &[(Field, String)], tag: &Id3v2Tag) -> [u8; 128] {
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
			// The genre is its place in the reader's list of names, and $FF
			// is a genre the list lacks.
			Field::Genre => {
				let name = value(tag, *field).text;
				let at = GENRES
					.iter()
					.position(|genre| genre.eq_ignore_ascii_case(&name));
				held.fill(at.and_then(|at| u8::try_from(at).ok()).unwrap_or(0xff));
			}
			// A value is cut to its field's width, so a date leaves its
			// year, and the comment is cut to the 28 bytes it has beside a
			// track. A character outside ISO-8859-1 becomes `?`. The tag
			// writer does the same.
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
	// The file as it is now, and the tag at its start.
	bytes: &'a [u8],
	walk: Option<&'a Walk>,
	// The tag with the edits in it.
	tag: &'a Id3v2Tag,
	// The file's ID3v1 tag, its last 128 bytes, when it holds one.
	old: Option<&'a [u8; 128]>,
}

impl Copy<'_> {
	// The order is what keeps the file safe: copy the file, save the tag
	// into the copy, put the edited fields into the copy's ID3v1 tag, read
	// the copy back, compare the edited fields, then every frame, then the
	// audio and the ID3v1 tag, flush the copy, and rename it over the file.
	// The writer is only ever given the copy, and the caller removes the
	// copy when a step fails.
	fn replace(&self, path: &Path, edits: &[(Field, String)]) -> Result<()> {
		// What follows the ID3v2 tag is the audio and the tags behind it.
		// An ID3v1 tag is the last 128 bytes of that, and a file too short
		// to hold them there is not saved.
		let before = &self.bytes[self.walk.map_or(0, |walk| walk.end)..];
		let cut = if self.old.is_some() { 128 } else { 0 };
		let Some(at) = before.len().checked_sub(cut) else {
			bail!(AUDIO_NOT_SAVED);
		};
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
		// attributes and its creation time, among other things.
		fs::copy(path, self.tmp)?;
		let mut copy = OpenOptions::new().read(true).write(true).open(self.tmp)?;
		self.tag.save_to(&mut copy, options(self.walk))?;
		let new = self.old.map(|old| set_old(*old, edits, self.tag));
		if let Some(new) = new.filter(|new| Some(new) != self.old) {
			copy.seek(SeekFrom::End(-128))?;
			copy.write_all(&new)?;
		}
		let mut saved = Vec::new();
		copy.rewind()?;
		copy.read_to_end(&mut saved)?;

		let parse = ParseOptions::new().read_properties(false);
		let read = MpegFile::read_from(&mut Cursor::new(&saved), parse);
		let read = read.map_err(|_| anyhow!(FRAME_NOT_SAVED))?;
		let none = Id3v2Tag::default();
		let tag = read.id3v2().unwrap_or(&none);
		for (field, text) in edits {
			// The genre is compared by its names, so a typed `17` may come
			// back as `Rock`.
			let typed = match field {
				Field::Genre => value(self.tag, *field).text,
				_ => text.clone(),
			};
			let label = field.label();
			ensure!(
				value(tag, *field).text == typed,
				FIELD_NOT_SAVED.replace("<label>", label)
			);
		}
		// Every frame that no edit names comes back, by the trial's own
		// comparison of the bytes. A frame of an edited field is left out,
		// since the field was read back above. The comment is one frame of
		// several, so its edit lets one comment go.
		let none = Walk::default();
		let old = self.walk.unwrap_or(&none);
		let new = match saved.starts_with(b"ID3") {
			true => walk(&saved).ok_or_else(|| anyhow!(FRAME_NOT_SAVED))?,
			false => Walk::default(),
		};
		// ID3v2.3 §4.2.1, Text information frames - details. A v2.3 date is
		// its year in `TYER`, its day and month in `TDAT`, and its time in
		// `TIME`, so an edit of the date names all three.
		let named = |walk: &Walk, id: &str| {
			let id = walk.newer(id);
			edits.iter().any(|(field, _)| match (field, id) {
				(Field::Date, "TDAT" | "TIME") => walk.version != 4,
				_ => id == field.id(),
			})
		};
		let comment = Field::Comment.id();
		let left = |frame: &Held| named(old, &frame.id) && old.newer(&frame.id) != comment;
		let (lost, rest) = unmatched(old, &new, &left);
		// What the copy holds beyond those frames is one frame for each ID
		// that an edit writes. A second one is a frame the save doubled.
		let mut ids: Vec<_> = rest.iter().map(|frame| &frame.id).collect();
		ids.sort();
		ensure!(
			lost.len() <= 1
				&& lost.iter().all(|frame| named(old, &frame.id))
				&& rest.iter().all(|frame| named(&new, &frame.id))
				&& ids.windows(2).all(|pair| pair[0] != pair[1]),
			FRAME_NOT_SAVED
		);
		// What follows the ID3v2 tag comes back byte for byte. In the ID3v1
		// tag, only a byte of a field that an edit names may differ.
		let after = &saved[new.end..];
		let named = |byte: usize| {
			let fields = edits.iter().map(|(field, _)| *field);
			let mut spans = fields.filter_map(|field| Some(old_span(field, self.old?)));
			spans.any(|span| span.contains(&byte))
		};
		let kept = |byte: usize| after[byte] == before[byte] || named(byte - at);
		ensure!(
			after.len() == before.len()
				&& after[..at] == before[..at]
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
	Other(TaggedFile),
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
		if probe.file_type() != Some(FileType::Mpeg) {
			return probe.read().map(Self::Other).map_err(|_| reason());
		}
		let bytes = fs::read(path).map_err(|_| reason())?;
		let mp3 = Mp3::read(&bytes).ok_or(UNREADABLE)?;
		Ok(Self::Mp3(bytes, Box::new(mp3)))
	}
}

// An mp3 as the tag reader gives it, with what its own bytes say.
struct Mp3 {
	file: MpegFile,
	// The ID3v2 tag at the start of the file, when there is one.
	walk: Option<Walk>,
	// Why a save would not be safe.
	locked: Option<String>,
}

impl Mp3 {
	fn read(bytes: &[u8]) -> Option<Self> {
		let read = |options| MpegFile::read_from(&mut Cursor::new(bytes), options);
		// One frame the reader can't parse fails its read of the whole file.
		// Its relaxed mode skips such a frame, so the rest of the tag still
		// shows, and the file can't be edited.
		let (file, whole) = match read(ParseOptions::new()) {
			Ok(file) => (file, true),
			Err(_) => {
				let relaxed = ParseOptions::new().parsing_mode(ParsingMode::Relaxed);
				(read(relaxed).ok()?, false)
			}
		};
		// The reader also finds a tag behind leading zeros or other bytes,
		// and a save would cut those bytes. Such a tag is not walked. It
		// shows as the reader gives it, and the file can't be edited.
		let walk = bytes.starts_with(b"ID3").then(|| walk(bytes)).flatten();
		let none = Id3v2Tag::default();
		let tag = file.id3v2().unwrap_or(&none);
		let locked = match &walk {
			_ if !whole => Some(UNREADABLE.into()),
			None if bytes.starts_with(b"ID3") || file.id3v2().is_some() => Some(UNREADABLE.into()),
			// A file with no tag gets the trial too, as a tag with no frame
			// that ends where the file starts. The writer looks for a tag
			// past the file's start, and it can take audio for one.
			None => trial(bytes, &Walk::default(), tag),
			// The reader takes the file's last 128 bytes for an ID3v1 tag
			// when they start with "TAG". Here they start inside the ID3v2
			// tag, so one of the two tags is not what it seems.
			Some(walk) if file.id3v1().is_some() && bytes[walk.end..].len() < 128 => {
				Some(UNREADABLE.into())
			}
			// The reader merges a second tag into the first, so the second
			// is found here by its header.
			Some(walk) if bytes[walk.end..].starts_with(b"ID3") => Some(TWO_TAGS.into()),
			Some(walk) => trial(bytes, walk, tag),
		};
		Some(Self { file, walk, locked })
	}
}

// The frames of an ID3v2 tag as its bytes hold them.
#[derive(Default)]
struct Walk {
	// The tag's major version: 2, 3, or 4.
	version: u8,
	// Where the tag ends in the file.
	end: usize,
	// Each frame, in the tag's order. The tag reader keeps one of a set of
	// repeated frames and skips an empty one, and this list holds them all.
	frames: Vec<Held>,
}

impl Walk {
	// The v2.4 name the reader gives a frame of an older tag.
	fn newer<'a>(&self, id: &'a str) -> &'a str {
		let newer = match self.version {
			2 => upgrade_v2(id),
			3 => upgrade_v3(id),
			_ => None,
		};
		newer.unwrap_or(id)
	}
}

// One frame as the tag's bytes hold it.
struct Held {
	id: String,
	// The flags that say how the body is stored. ID3v2.3 §3.3.1, Frame
	// header flags, has compression, encryption, and a group byte.
	// ID3v2.4.0-structure §4.1.2, Frame format flags, adds
	// unsynchronisation and a data length indicator. The same bytes under
	// another of these flags are another body.
	form: u8,
	body: Vec<u8>,
}

// Walks the ID3v2 tag at the start of `bytes` without the tag reader, which
// drops frames as it reads. `None` is a tag this can't walk.
fn walk(bytes: &[u8]) -> Option<Walk> {
	// ID3v2.4.0-structure §6.2, Synchsafe integers. Seven bits to a byte,
	// and the top bit of each byte is clear.
	let synchsafe = |bytes: &[u8]| {
		let safe = bytes.iter().all(|byte| *byte < 0x80);
		safe.then(|| bytes.iter().fold(0, |n, byte| n << 7 | usize::from(*byte)))
	};
	let number = |bytes: &[u8]| bytes.iter().fold(0, |n, byte| n << 8 | usize::from(*byte));

	// ID3v2.3 §3.1, ID3v2 header, and ID3v2.4.0-structure §3.1, ID3v2
	// header. It is "ID3", the version in two bytes, a flags byte, and the
	// size of what follows as a synchsafe integer. ID3v2.2.0 §3.1 has the
	// same ten bytes.
	let header = bytes.get(..10)?;
	let (version, flags) = (header[3], header[5]);
	if !header.starts_with(b"ID3") || !(2..=4).contains(&version) {
		return None;
	}
	let size = synchsafe(&header[6..])?;
	// ID3v2.4.0-structure §3.4, ID3v2 footer. Flag bit 4 says ten more bytes
	// follow the tag.
	let footer = if version == 4 && flags & 0x10 != 0 {
		10
	} else {
		0
	};
	let end = 10 + size + footer;
	bytes.get(..end)?;
	let body = &bytes[10..10 + size];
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
	let body: Cow<[u8]> = if version < 4 && flags & 0x80 != 0 {
		let plain = body.iter().enumerate();
		let plain = plain.filter(|(at, byte)| **byte != 0 || *at == 0 || body[at - 1] != 0xff);
		plain.map(|(_, byte)| *byte).collect()
	} else {
		body.into()
	};
	let mut rest = &body[..];
	// ID3v2.3 §3.2, ID3v2 extended header: its size is a plain number that
	// leaves its own four bytes out. ID3v2.4.0-structure §3.2, Extended
	// header: its size is synchsafe and counts the whole of it.
	if version > 2 && flags & 0x40 != 0 {
		let size = rest.get(..4)?;
		let skip = match version {
			3 => number(size).checked_add(4)?,
			_ => synchsafe(size)?,
		};
		rest = rest.get(skip..)?;
	}
	// ID3v2.3 §3.3, ID3v2 frame overview: a frame's header is a four
	// character ID of A to Z and 0 to 9, a four byte size, and two flag
	// bytes. ID3v2.4.0-structure §4 makes the size synchsafe. ID3v2.2.0
	// §3.2, ID3v2 frames overview: a three character ID and a three byte
	// size. The padding after the last frame is $00 bytes.
	let (name, head) = if version == 2 { (3, 6) } else { (4, 10) };
	let mut frames = Vec::new();
	while rest.first().is_some_and(|byte| *byte != 0) {
		let header = rest.get(..head)?;
		let id = &header[..name];
		if !id
			.iter()
			.all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
		{
			return None;
		}
		let size = match version {
			2 => number(&header[3..6]),
			3 => number(&header[4..8]),
			_ => synchsafe(&header[4..8])?,
		};
		// ID3v2.4.0-structure §3.1, ID3v2 header. Flag bit 7 of a v2.4 tag
		// says each of its frames is unsynchronised, as a frame's own flag
		// bit 1 does.
		let form = match version {
			3 => header[9] & 0xe0,
			4 => header[9] & 0x4f | flags >> 6 & 0x02,
			_ => 0,
		};
		let after = rest.get(size.checked_add(head)?..)?;
		frames.push(Held {
			id: String::from_utf8_lossy(id).into_owned(),
			form,
			body: rest[head..head + size].to_vec(),
		});
		rest = after;
	}
	let padded = rest.iter().all(|byte| *byte == 0);
	padded.then_some(Walk {
		version,
		end,
		frames,
	})
}

// A v2.4 tag stays v2.4. A v2.3 tag stays v2.3, and a v2.2 tag is saved as
// v2.3, because the writer has no v2.2.
fn options(walk: Option<&Walk>) -> WriteOptions {
	WriteOptions::new().use_id3v23(walk.is_some_and(|walk| walk.version != 4))
}

// Saves the tag in memory with nothing edited, in the version a real save
// would write, and walks the result. The reason says what a save would
// break. The writer needs the audio to tell what kind of file it has, so the
// trial copies the whole file.
fn trial(bytes: &[u8], walk: &Walk, tag: &Id3v2Tag) -> Option<String> {
	let mut saved = Cursor::new(bytes.to_vec());
	let wrote = tag.save_to(&mut saved, options(Some(walk)));
	let saved = saved.into_inner();
	let options = ParseOptions::new().read_properties(false);
	let read = MpegFile::read_from(&mut Cursor::new(&saved), options);
	// A tag with no frame is saved as no tag at all.
	let after = match saved.starts_with(b"ID3") {
		true => self::walk(&saved),
		false => Some(Walk::default()),
	};
	let (Ok(()), Ok(_), Some(after)) = (wrote, read, after) else {
		return Some(TRIAL_FAILED.into());
	};
	let (lost, added) = unmatched(walk, &after, &|_| false);
	// The reader drops a repeated frame and an empty one, and a tag that
	// comes back with fewer frames for it has the count's reason below. A
	// save that splits a date hides such a frame from the count, and then
	// the frame is named here.
	let short = after.frames.len() < walk.frames.len();
	let twice = |id: &str| walk.frames.iter().filter(|frame| frame.id == id).count() > 1;
	let spare = |frame: &Held| short && (frame.body.is_empty() || twice(&frame.id));
	let changed = lost.iter().find(|frame| !spare(frame)).or(added.first());
	if let Some(frame) = changed {
		return Some(FRAME_CHANGED.replace("<id>", &frame.id));
	}
	// What follows the tag comes back byte for byte. The writer finds the
	// tag it replaces by a search of its own, and where it takes that tag to
	// end somewhere else, a save moves or cuts the audio.
	if saved[after.end..] != bytes[walk.end..] {
		return Some(AUDIO_CHANGED.into());
	}
	short.then(|| FRAME_DROPPED.into())
}

// What a frame holds, as the comparison sees it.
#[derive(PartialEq)]
enum Content<'a> {
	// A body as its tag stores it, with the flags that say how.
	Bytes(u8, Cow<'a, [u8]>),
	// The text of a text frame, whatever its encoding.
	Text(String),
	// The language, the description, and the text of a comment or a lyrics
	// frame, whatever the encoding of the two strings.
	Words([u8; 3], String, String),
	// The names of the genre frame. A v2.3 save respells `Remix` as `(RX)`.
	Genre(Vec<String>),
}

// What the frame named `id` holds in a tag of `version`. The reader's own
// view of a frame is never used, because it leaves out what the reader
// dropped as it parsed the frame.
fn content<'a>(id: &str, frame: &'a Held, version: u8) -> Content<'a> {
	let body = &frame.body;
	let plain = frame.form == 0;
	// ID3v2.3 §4.2, Text information frames. Each ID that starts with "T"
	// is one.
	if plain
		&& id.starts_with('T')
		&& let Some(text) = text(body)
	{
		if id != Field::Genre.id() {
			return Content::Text(text);
		}
		let id = FrameId::Valid(Cow::Borrowed(Field::Genre.id()));
		let mut tag = Id3v2Tag::default();
		tag.insert(Frame::Text(TextInformationFrame::new(
			id,
			TextEncoding::UTF8,
			text,
		)));
		let names = tag.genres().into_iter().flatten();
		return Content::Genre(names.map(String::from).collect());
	}
	// ID3v2.3 §4.11, Comments, and §4.9, Unsychronised lyrics/text
	// transcription. Both bodies are an encoding byte, a language of three
	// bytes, a description that a terminator ends, and the text. Each string
	// is decoded on its own, because a program may leave the mark off an
	// empty description. A text with no mark has the description's byte
	// order, as the reader takes it. A body with no terminator, or a string
	// that doesn't decode, is compared by its bytes.
	if plain
		&& let ("COMM" | "USLT", [encoding, a, b, c, rest @ ..]) = (id, &body[..])
		&& let Some((about, said)) = split(*encoding, rest)
		&& let Some(said) = decode(*encoding, said, mark(about))
		&& let Some(about) = decode(*encoding, about, None)
	{
		return Content::Words([*a, *b, *c], about, said);
	}
	// ID3v2.3 §4.3, URL link frames. Each ID that starts with "W" holds a
	// URL, and what follows a $00 in it is to be ignored. The reader drops
	// the $00 bytes that end a URL, so those are no part of it. Bytes behind
	// a $00 inside the URL still are, since a save would lose them. §4.3.2,
	// User defined URL link frame, puts an encoding byte and a terminated
	// description in front of the URL of `WXXX`, and those keep their bytes.
	if plain && id.starts_with('W') {
		let url = match (id, body.split_first()) {
			("WXXX", Some((encoding, rest))) => split(*encoding, rest).map(|(_, url)| url),
			("WXXX", None) => None,
			_ => Some(&body[..]),
		};
		if let Some(url) = url {
			let nulls = url.iter().rev().take_while(|byte| **byte == 0).count();
			return Content::Bytes(0, body[..body.len() - nulls].into());
		}
	}
	// ID3v2.2.0 §4.15, Attached picture, gives `PIC` a three character
	// image format where ID3v2.3 §4.15 gives `APIC` a MIME type and $00.
	// The rest of the two bodies is the same.
	let mime: &[u8] = match (version, id, body.get(1..4)) {
		(2, "APIC", Some(b"PNG")) => b"image/png\0",
		(2, "APIC", Some(b"JPG")) => b"image/jpeg\0",
		_ => return Content::Bytes(frame.form, body.into()),
	};
	Content::Bytes(0, [&body[..1], mime, &body[4..]].concat().into())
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

// Matches each frame of `old` to a frame of `new` that holds the same, and
// gives the frames of `old` with no match, then the frames of `new` that
// matched none. `old` is a file's tag and `new` is what a save made of it.
// The order of the frames may differ, and so may their status flags. A
// frame of `old` that `left` names is left out.
fn unmatched<'a>(
	old: &'a Walk,
	new: &'a Walk,
	left: &dyn Fn(&Held) -> bool,
) -> (Vec<&'a Held>, Vec<&'a Held>) {
	// A v2.2 tag is saved as v2.3, so each of its frames goes by the v2.4
	// name the reader gives it, and so does the saved frame.
	let key = |walk: &'a Walk, frame: &'a Held| {
		let id = match old.version {
			2 => walk.newer(&frame.id),
			_ => &frame.id,
		};
		(id, content(id, frame, walk.version))
	};
	let mut rest: Vec<_> = new
		.frames
		.iter()
		.map(|frame| (key(new, frame), frame))
		.collect();
	let mut lost = Vec::new();
	for frame in old.frames.iter().filter(|frame| !left(frame)) {
		let key = key(old, frame);
		match rest.iter().position(|(other, _)| *other == key) {
			Some(at) => drop(rest.remove(at)),
			None => lost.push(frame),
		}
	}
	// ID3v2.3 §4.2.1, Text information frames - details. A v2.3 save writes
	// a date as its year in `TYER`, its day and month as DDMM in `TDAT`,
	// and its hour and minute as HHMM in `TIME`. The file's date frame
	// matches those when they spell its text and nothing else. A save that
	// writes one of the three twice has doubled a frame, and matches none.
	const PARTS: [&str; 3] = ["TYER", "TDAT", "TIME"];
	let part = |id: &str| {
		let once = new.frames.iter().filter(|frame| frame.id == id).count() < 2;
		match rest.iter().find(|(_, frame)| frame.id == id) {
			None if once => Some(None),
			Some(((_, Content::Text(text)), _)) if once => Some(Some(text.as_str())),
			_ => None,
		}
	};
	let spelled = || {
		let mut date = part(PARTS[0])??.to_string();
		if let Some(day) = part(PARTS[1])? {
			date += &format!("-{}-{}", day.get(2..)?, day.get(..2)?);
		}
		if let Some(time) = part(PARTS[2])? {
			date += &format!("T{}:{}", time.get(..2)?, time.get(2..)?);
		}
		Some(Content::Text(date))
	};
	let date = |frame: &&Held| old.newer(&frame.id) == Field::Date.id();
	if let (3, Some(at)) = (new.version, lost.iter().position(date))
		&& spelled().is_some_and(|date| date == key(old, lost[at]).1)
	{
		lost.remove(at);
		rest.retain(|(_, frame)| !PARTS.contains(&&frame.id[..]));
	}
	(lost, rest.into_iter().map(|(_, frame)| frame).collect())
}

// Text as one line of a screen.
fn line(text: &str) -> String {
	text.replace('\0', " / ").replace(['\n', '\r'], " ")
}

// A picture's row: its type and its size, without its bytes.
fn size(picture: &Picture) -> String {
	let mime = picture.mime_type().map_or("", |mime| mime.as_str());
	format!("{mime}, {} bytes", picture.data().len())
}

// One of the ten fields as the tag holds it. A field with several values or
// a line break can't be edited, because an edit would flatten it.
fn value(tag: &Id3v2Tag, field: Field) -> Value {
	let id = FrameId::Valid(Cow::Borrowed(field.id()));
	let text: Cow<str> = match (field, tag.get(&id)) {
		(Field::Comment, _) => comment(tag).map_or("".into(), |frame| match frame {
			Frame::Comment(f) => f.content.as_ref().into(),
			_ => "".into(),
		}),
		// The genre shows by its names, so `(17)` shows as `Rock`.
		(Field::Genre, _) => tag.genres().map_or("".into(), |names| {
			names.collect::<Vec<_>>().join("\0").into()
		}),
		(_, Some(Frame::Text(f))) => f.value.as_ref().into(),
		(_, Some(Frame::Timestamp(f))) => f.timestamp.to_string().into(),
		_ => "".into(),
	};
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
		text: line(&text),
		locked,
	}
}

// The comment is the first comment frame with an empty description. A tag
// can hold more of them, one to a language.
fn comment(tag: &Id3v2Tag) -> Option<&Frame<'static>> {
	tag.iter()
		.find(|frame| matches!(frame, Frame::Comment(f) if f.description.is_empty()))
}

// Every frame that is not one of the ten fields, in the tag's order.
fn rows(tag: &Id3v2Tag) -> Vec<Row> {
	let comment = comment(tag);
	let field = |frame: &Frame<'static>| {
		let named = Field::ALL.iter().any(|field| field.id() == frame.id_str());
		match frame {
			Frame::Comment(_) => comment.is_some_and(|first| std::ptr::eq(first, frame)),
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
