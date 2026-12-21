//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	fs,
	path::{self, Path, PathBuf},
};

/// One second of quiet mp3 audio with no tag. `tests/fixtures/NOTICE.txt`
/// says where it came from.
pub const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/quiet.mp3");

/// An empty folder of one test's own. Its path goes through
/// `path::absolute`, the call vibez makes before it writes a path. That call
/// folds a `//`, and the target folder's path can hold one, so without it a
/// path a test expects as text would differ from the one vibez wrote.
pub fn tmp(name: &str) -> PathBuf {
	let dir = path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join(name);
	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).unwrap();
	dir
}

// ID3v2.3 §3.3, ID3v2 frame overview. A frame is a four character ID, the
// size of what follows the header as four bytes, two flag bytes, and the
// body.
fn frame(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
	let size = u32::try_from(body.len()).unwrap();
	[id, &size.to_be_bytes()[..], &[0, 0], body].concat()
}

// ID3v2.3 §4.2, Text information frames. The body is an encoding byte, $00
// for ISO-8859-1, and then the text.
fn text(id: &[u8; 4], value: &str) -> Vec<u8> {
	assert!(value.is_ascii());
	frame(id, &[&[0], value.as_bytes()].concat())
}

/// Writes the fixture's audio to `file` with an ID3v2.3 tag in front of it.
/// The tag is built here byte by byte from the specification, so the tag
/// reader under test never wrote what it reads.
pub fn tagged(file: &Path, artist: &str, title: &str, album: &str, picture: &[u8]) {
	// ID3v2.3 §4.15, Attached picture. The body is an encoding byte, the
	// MIME type and $00, the picture type ($03 is the front cover), the
	// description and $00, and the picture's bytes. The description is empty.
	let apic = [&[0][..], b"image/png\0", &[3], b"\0", picture].concat();
	let frames = [
		text(b"TPE1", artist),
		text(b"TIT2", title),
		text(b"TALB", album),
		frame(b"APIC", &apic),
	]
	.concat();
	// ID3v2.3 §3.1, ID3v2 header. It is "ID3", the version $03 00, a flags
	// byte, and the tag's size without this header, seven bits to a byte.
	let size = frames.len();
	assert!(size < 1 << 28);
	let size = [size >> 21, size >> 14, size >> 7, size].map(|bits| (bits & 0x7f) as u8);
	let audio = fs::read(FIXTURE).unwrap();
	let tag = [b"ID3\x03\x00\x00", &size[..], &frames, &audio].concat();
	fs::write(file, tag).unwrap();
}
