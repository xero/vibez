//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	borrow::Cow,
	fmt::Debug,
	fs,
	io::Cursor,
	path::{Path, PathBuf},
	time::Duration,
};

use lofty::{
	config::{ParseOptions, WriteOptions},
	file::{AudioFile, FileType, TaggedFile, TaggedFileExt},
	id3::v2::{Frame, FrameId, Id3v2Tag, upgrade_v2, upgrade_v3},
	mpeg::MpegFile,
	picture::Picture,
	probe::Probe,
	tag::{Accessor, ItemKey, TagExt},
};

/// Why a file that is not an mp3 can't be edited. Each file reason follows
/// the file's name, as `<file name>: <reason>`.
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
/// Why a field with several values can't be edited. Each field reason
/// follows the field's label, as `<label>: <reason>`.
pub const SEVERAL: &str = "read-only, the field holds several values";
/// Why a field with a line break can't be edited.
pub const LINE_BREAK: &str = "read-only, the field holds a line break";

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
	/// Why the file can't be edited. The text follows the file's name.
	pub locked: Option<String>,
}

impl Tags {
	/// Reads the full tags of the file at `path`. An mp3 that holds an ID3v2
	/// tag gets a trial save in memory, and the file is read-only when the
	/// tag would not come back the same. The trial copies the whole file in
	/// memory and writes nothing to disk.
	pub fn read(path: &Path) -> Self {
		let mut tags = Self {
			path: path.to_path_buf(),
			..Self::default()
		};
		match Source::read(path) {
			Ok(Source::Mp3(mp3)) => {
				let version = mp3.walk.as_ref().map(|walk| walk.version);
				tags.format = version.map_or("mp3".into(), |n| format!("mp3, ID3v2.{n}"));
				tags.length = mp3.file.properties().duration();
				if let Some(tag) = mp3.file.id3v2() {
					tags.fields = Field::ALL.map(|field| value(tag, field));
					tags.rows = rows(tag);
				}
				tags.locked = mp3.locked;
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

// A file as a read and a save both need it.
enum Source {
	Mp3(Box<Mp3>),
	Other(TaggedFile),
}

impl Source {
	// The error is the reason nothing of the file can be shown. As in `open`,
	// the file's content picks the format and its extension breaks a tie.
	fn read(path: &Path) -> Result<Self, &'static str> {
		let reason = || match path.is_file() {
			true => UNREADABLE,
			false => NO_FILE,
		};
		let probe = Probe::open(path).map_err(|_| reason())?;
		let probe = probe.guess_file_type().map_err(|_| reason())?;
		if probe.file_type() != Some(FileType::Mpeg) {
			return probe.read().map(Self::Other).map_err(|_| reason());
		}
		let bytes = fs::read(path).map_err(|_| reason())?;
		let mp3 = Mp3::read(&bytes).ok_or(UNREADABLE)?;
		Ok(Self::Mp3(Box::new(mp3)))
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
		let file = MpegFile::read_from(&mut Cursor::new(bytes), ParseOptions::new()).ok()?;
		// The reader also finds a tag behind leading zeros or other bytes,
		// and a save would cut those bytes. Such a tag is not walked, so the
		// file can't be read.
		let walk = match bytes.starts_with(b"ID3") {
			true => Some(walk(bytes)?),
			false if file.id3v2().is_some() => return None,
			false => None,
		};
		let none = Id3v2Tag::default();
		let tag = file.id3v2().unwrap_or(&none);
		let locked = walk.as_ref().and_then(|walk| {
			// The reader merges a second tag into the first, so the second
			// is found here by its header.
			if bytes[walk.end..].starts_with(b"ID3") {
				return Some(TWO_TAGS.into());
			}
			trial(bytes, walk, tag)
		});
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
	// Each frame's ID, in the tag's order. The tag reader keeps one of a set
	// of repeated frames and skips an empty one, and this list holds them
	// all.
	ids: Vec<String>,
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
			3 => 4 + number(size),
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
	let mut ids = Vec::new();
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
		rest = rest.get(head + size..)?;
		ids.push(String::from_utf8_lossy(id).into_owned());
	}
	let padded = rest.iter().all(|byte| *byte == 0);
	padded.then_some(Walk { version, end, ids })
}

// A v2.4 tag stays v2.4. A v2.3 tag stays v2.3, and a v2.2 tag is saved as
// v2.3, because the writer has no v2.2.
fn options(walk: Option<&Walk>) -> WriteOptions {
	WriteOptions::new().use_id3v23(walk.is_some_and(|walk| walk.version != 4))
}

// Saves the tag in memory with nothing edited, in the version a real save
// would write, and reads the result back. The reason says what a save would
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
	let (Ok(()), Ok(read), Some(count)) = (wrote, read, after) else {
		return Some(TRIAL_FAILED.into());
	};
	let none = Id3v2Tag::default();
	let (before, after) = (keys(tag), keys(read.id3v2().unwrap_or(&none)));
	let ids = changed(&before, &after);
	if let Some(first) = ids.first() {
		// The reader gives a frame of an older tag its v2.4 name, and the
		// reason names the frame as the file holds it.
		let newer = |id: &str| match walk.version {
			2 => upgrade_v2(id),
			3 => upgrade_v3(id),
			_ => None,
		};
		let held = walk.ids.iter().map(String::as_str);
		let held = held
			.clone()
			.find(|id| ids.contains(&newer(id).unwrap_or(id)));
		return Some(FRAME_CHANGED.replace("<id>", held.unwrap_or(first)));
	}
	// The comparison sees the tag as the reader gives it, after the reader
	// dropped the repeated and the empty frames. The count sees those.
	(count.ids.len() < walk.ids.len()).then(|| FRAME_DROPPED.into())
}

// One frame as the comparison sees it: its ID and what it holds.
type Key = (String, Vec<u8>);

// The tag's frames for the comparison, in an order of their own. The reader's
// own equality is never used, because on a text frame it compares the ID
// alone.
fn keys(tag: &Id3v2Tag) -> Vec<Key> {
	let key = |frame: &Frame| {
		let id = frame.id_str();
		// The genre is the same when its names are. A v2.3 save respells
		// `Remix` as `(RX)`.
		let held = match tag.genres() {
			Some(names) if id == Field::Genre.id() => bytes(names.collect::<Vec<_>>()),
			_ => content(frame),
		};
		(id.to_string(), held)
	};
	let mut keys: Vec<Key> = tag.iter().map(key).collect();
	keys.sort();
	keys
}

fn bytes(parts: impl Debug) -> Vec<u8> {
	format!("{parts:?}").into_bytes()
}

// What a frame holds, without its flags and its text encoding, which a save
// may change.
fn content(frame: &Frame) -> Vec<u8> {
	let children = |frames: &[Frame]| -> Vec<Key> {
		let key = |frame: &Frame| (frame.id_str().to_string(), content(frame));
		frames.iter().map(key).collect()
	};
	match frame {
		Frame::Text(f) => bytes(&f.value),
		Frame::Timestamp(f) => bytes(f.timestamp),
		Frame::UserText(f) => bytes((&f.description, &f.content)),
		Frame::Url(f) => bytes(f.url()),
		Frame::UserUrl(f) => bytes((&f.description, &f.content)),
		Frame::Comment(f) => bytes((f.language, &f.description, &f.content)),
		Frame::UnsynchronizedText(f) => bytes((f.language, &f.description, &f.content)),
		Frame::Picture(f) => {
			let picture = &f.picture;
			let about = (
				picture.mime_type(),
				picture.pic_type(),
				picture.description(),
			);
			[&bytes(about), picture.data()].concat()
		}
		Frame::Popularimeter(f) => bytes((&f.email, f.rating, f.counter)),
		Frame::KeyValue(f) => bytes(&f.key_value_pairs),
		Frame::RelativeVolumeAdjustment(f) => {
			// A hash map gives its entries in an order of its own.
			let mut channels: Vec<_> = f.channels.values().map(bytes).collect();
			channels.sort();
			bytes((&f.identification, channels))
		}
		Frame::UniqueFileIdentifier(f) => bytes((&f.owner, &f.identifier)),
		Frame::Ownership(f) => bytes((&f.price_paid, &f.date_of_purchase, &f.seller)),
		Frame::EventTimingCodes(f) => bytes((f.timestamp_format, &f.events)),
		Frame::Private(f) => bytes((&f.owner, &f.private_data)),
		Frame::Chapter(f) => bytes((&f.id, &f.times, &f.offsets, children(&f.children))),
		Frame::TableOfContents(f) => bytes((&f.id, f.flags, &f.entries, children(&f.children))),
		Frame::Binary(f) => f.data.to_vec(),
		_ => bytes(frame),
	}
}

// The IDs of the frames `before` holds and `after` lacks, a changed frame
// among them. When there is none, the IDs of the frames only `after` holds.
// Both lists are sorted, and a frame that is there twice counts twice.
fn changed<'a>(before: &'a [Key], after: &'a [Key]) -> Vec<&'a str> {
	let (mut lost, mut added) = (Vec::new(), Vec::new());
	let (mut b, mut a) = (0, 0);
	loop {
		match (before.get(b), after.get(a)) {
			(Some(old), Some(new)) if old == new => (b, a) = (b + 1, a + 1),
			(Some(old), Some(new)) if old > new => {
				added.push(new.0.as_str());
				a += 1;
			}
			(Some(old), _) => {
				lost.push(old.0.as_str());
				b += 1;
			}
			(None, Some(new)) => {
				added.push(new.0.as_str());
				a += 1;
			}
			(None, None) => break,
		}
	}
	if lost.is_empty() { added } else { lost }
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
