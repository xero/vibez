//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

mod common;

use std::path::PathBuf;
use std::{fs, path::Path};

use vibez::model::playlist::{self, Store};
use vibez::model::{self, Track};

use common::tmp;

#[test]
fn tags() {
	// A few bytes stand in for the picture. The reader hands them back as
	// they are and never decodes them.
	let picture = b"\x89PNG stand-in";
	let file = tmp("tags").join("tagged.mp3");
	common::tagged(&file, "converge", "jane doe", "the album", picture);

	let track = Track::read(&file);
	assert_eq!(track.path, file);
	assert_eq!(track.artist.as_deref(), Some("converge"));
	assert_eq!(track.title, "jane doe");
	assert_eq!(track.album.as_deref(), Some("the album"));
	// The fixture is one second of audio, and the length comes from the
	// audio, because the tag carries none.
	let length = track.length.as_secs_f64();
	assert!((0.9..=1.2).contains(&length), "length {length}");
	assert_eq!(model::picture(&file).as_deref(), Some(&picture[..]));

	// With no tag, the file name is the title.
	let bare = Track::read(Path::new(common::FIXTURE));
	assert_eq!(bare.title, "quiet.mp3");
	assert_eq!((bare.artist, bare.album), (None, None));
	let length = bare.length.as_secs_f64();
	assert!((0.9..=1.2).contains(&length), "length {length}");
	assert_eq!(model::picture(Path::new(common::FIXTURE)), None);
}

#[test]
fn search() {
	let dir = tmp("search");
	let (music, library) = (dir.join("music"), dir.join("library"));
	for file in [
		"music/b.mp3",
		"music/a/1.flac",
		"music/a/deep/2.WAV",
		"music/a/notes.txt",
		"music/a/cover.jpg",
		"music/a/video.m4v",
		"music/a/mp3",
		"music/z.ogg",
		"library/c.mp3",
	] {
		let file = dir.join(file);
		fs::create_dir_all(file.parent().unwrap()).unwrap();
		fs::write(file, "").unwrap();
	}
	let paths = |names: &[&str]| names.iter().map(|n| dir.join(n)).collect::<Vec<_>>();

	// A folder search takes the audio extensions in any case, goes through
	// the subfolders, and sorts by path.
	let found = paths(&[
		"music/a/1.flac",
		"music/a/deep/2.WAV",
		"music/b.mp3",
		"music/z.ogg",
	]);
	assert_eq!(model::search(&music).unwrap(), found);

	// A file named directly is taken whatever its extension. The command
	// line's paths win over the library folder, and they keep their order.
	let given = paths(&["music/a/notes.txt", "music/z.ogg", "music/a"]);
	assert_eq!(
		model::queue(&given, Some(&library)).unwrap(),
		paths(&[
			"music/a/notes.txt",
			"music/z.ogg",
			"music/a/1.flac",
			"music/a/deep/2.WAV",
		])
	);

	// With no path the library folder is searched, and with neither the
	// queue is empty.
	assert_eq!(
		model::queue(&[], Some(&library)).unwrap(),
		paths(&["library/c.mp3"])
	);
	assert_eq!(model::queue(&[], None).unwrap(), paths(&[]));

	// A path that doesn't exist is an error that names it.
	let missing = paths(&["music/b.mp3", "music/nope.mp3"]);
	let error = format!("{:#}", model::queue(&missing, None).unwrap_err());
	assert!(error.contains(&missing[1].display().to_string()), "{error}");

	// A subfolder that can't be read is skipped, and the search goes on. The
	// folder the search was given still fails with an error that names it.
	// File modes are Unix's, and root reads past them, so this part needs
	// Unix and a user who isn't root.
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		let locked = music.join("a/locked");
		fs::create_dir(&locked).unwrap();
		let mode = |mode| fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
		mode(0o000);
		let (around, into) = (model::search(&music), model::search(&locked));
		// The mode goes back before anything can fail, so the next run can
		// clear the folder.
		mode(0o755);
		assert_eq!(around.unwrap(), found);
		let error = format!("{:#}", into.unwrap_err());
		assert!(error.contains(&locked.display().to_string()), "{error}");
	}
}

/// Every file under `dir` with its bytes, sorted, so two calls show whether
/// anything was written between them.
fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
	let mut found = vec![];
	for entry in fs::read_dir(dir).unwrap().flatten() {
		let path = entry.path();
		if path.is_dir() {
			found.extend(tree(&path));
		} else {
			found.push((path.clone(), fs::read(path).unwrap()));
		}
	}
	found.sort();
	found
}

#[test]
fn playlist_file() {
	let dir = tmp("playlist_file");
	let (a, b) = (dir.join("a.mp3"), dir.join("sub").join("b c.mp3"));
	fs::write(&a, "").unwrap();

	// A hand-written file: a byte order mark, both line ends, tags and
	// comments, blank lines, and a last line with no end. A relative entry
	// resolves against the folder that holds the file.
	let hand = dir.join("hand.m3u8");
	let text = format!(
		"\u{feff}#EXTM3U\r\n\r\n#EXTINF:1,a song\r\n{}\r\n  \n# a comment\nsub/b c.mp3\n../up.mp3",
		a.display()
	);
	fs::write(&hand, text).unwrap();
	let up = dir.join("..").join("up.mp3");
	assert_eq!(playlist::read(&hand).unwrap(), [&*a, &*b, &*up]);

	// A playlist file as a PATH stands for its entries, by either extension
	// in any letter case. Any other file is still taken as it is.
	let old = dir.join("OLD.M3U");
	fs::write(&old, "sub/b c.mp3\n").unwrap();
	assert_eq!(
		model::queue(&[a.clone(), hand.clone(), old], None).unwrap(),
		[&*a, &*a, &*b, &*up, &*b]
	);

	// A file that isn't UTF-8 is an error that names the file.
	let latin = dir.join("latin.m3u");
	fs::write(&latin, b"caf\xe9.mp3\n").unwrap();
	for error in [
		playlist::read(&latin).unwrap_err(),
		model::queue(std::slice::from_ref(&latin), None).unwrap_err(),
	] {
		let error = format!("{error:#}");
		assert!(error.contains(&latin.display().to_string()), "{error}");
	}

	// The written form: UTF-8 with no byte order mark, one absolute path to
	// a line, `\n` line ends, and no tag line. A relative path is resolved
	// against the working folder before it is written.
	let lists = dir.join("lists");
	let store = Store::new(&lists);
	let written = lists.join("mix.m3u8");
	store
		.create("mix", &[a.clone(), "rel.mp3".into(), b.clone()])
		.unwrap();
	let rel = std::env::current_dir().unwrap().join("rel.mp3");
	let text = format!("{}\n{}\n{}\n", a.display(), rel.display(), b.display());
	assert_eq!(fs::read_to_string(&written).unwrap(), text);
	assert_eq!(store.read("mix").unwrap(), [a.clone(), rel, b]);

	// A path that can't be read back as it was is refused, and the failed
	// save leaves the old list as it was.
	let before = tree(&dir);
	// Only Unix adds a second path, so elsewhere the `mut` is unused.
	#[cfg_attr(not(unix), allow(unused_mut))]
	let mut bad = vec![dir.join("two\nlines.mp3")];
	#[cfg(unix)]
	{
		use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
		bad.push(dir.join(OsStr::from_bytes(b"caf\xe9.mp3")));
	}
	for path in bad {
		let entries = [a.clone(), path];
		assert!(store.save("mix", &entries).is_err(), "{entries:?}");
		assert!(store.add("mix", &entries[1..]).is_err(), "{entries:?}");
		assert!(store.create("other", &entries).is_err(), "{entries:?}");
	}
	assert_eq!(tree(&dir), before);
}

#[test]
fn playlist_store() {
	let dir = tmp("playlist_store");
	let lists = dir.join("lists");
	let store = Store::new(&lists);
	let tracks = |names: &[&str]| names.iter().map(|n| dir.join(n)).collect::<Vec<_>>();

	// A folder that isn't there holds no playlists, and asking makes none.
	assert_eq!(store.names().unwrap(), [""; 0]);
	assert!(!lists.exists());

	// The first write makes the folder. The names sort as Rust orders
	// strings, and only the `.m3u8` files in the folder itself count.
	store.create("b side", &tracks(&["1.mp3"])).unwrap();
	store.create("Zed", &[]).unwrap();
	store.create("a", &tracks(&["2.mp3", "1.mp3"])).unwrap();
	fs::create_dir_all(lists.join("sub")).unwrap();
	fs::create_dir_all(lists.join("folder.m3u8")).unwrap();
	for file in ["notes.txt", "old.m3u", ".hidden.m3u8", "sub/deep.m3u8"] {
		fs::write(lists.join(file), "").unwrap();
	}
	assert_eq!(store.names().unwrap(), ["Zed", "a", "b side"]);
	assert_eq!(store.read("a").unwrap(), tracks(&["2.mp3", "1.mp3"]));
	assert_eq!(store.read("Zed").unwrap(), tracks(&[]));

	// Add, save, rename, and delete.
	store.add("a", &tracks(&["3.mp3"])).unwrap();
	assert_eq!(
		store.read("a").unwrap(),
		tracks(&["2.mp3", "1.mp3", "3.mp3"])
	);
	store.save("a", &tracks(&["3.mp3", "2.mp3"])).unwrap();
	assert_eq!(store.read("a").unwrap(), tracks(&["3.mp3", "2.mp3"]));
	store.rename("a", "c").unwrap();
	assert_eq!(store.names().unwrap(), ["Zed", "b side", "c"]);
	assert_eq!(store.read("c").unwrap(), tracks(&["3.mp3", "2.mp3"]));
	store.delete("Zed").unwrap();
	assert_eq!(store.names().unwrap(), ["b side", "c"]);

	// From here nothing is written. A file outside the folder stands in for
	// what a name must never reach.
	fs::write(dir.join("out.m3u8"), "kept\n").unwrap();
	let before = tree(&dir);
	let one = tracks(&["1.mp3"]);

	// A name that exists can't be made again or renamed onto, and a playlist
	// that isn't there can't be read or changed.
	assert!(store.create("c", &one).is_err());
	assert!(store.rename("b side", "c").is_err());
	assert!(store.read("nope").is_err());
	assert!(store.add("nope", &one).is_err());
	assert!(store.save("nope", &one).is_err());
	assert!(store.rename("nope", "new").is_err());
	assert!(store.delete("nope").is_err());

	// Refused names: empty, a leading period, a name that leaves the folder,
	// and each thing Windows refuses in a file name, which is a reserved
	// character, a control character, a reserved device name with or without
	// an extension, and a period or a space at the end.
	for name in [
		"",
		".hidden",
		"..",
		"../out",
		"sub/deep",
		"..\\out",
		"a<b",
		"a>b",
		"a:b",
		"a\"b",
		"a|b",
		"a?b",
		"a*b",
		"a\0b",
		"a\tb",
		"a\x1fb",
		"CON",
		"nul",
		"Com1",
		"LPT9",
		"COM\u{b9}",
		"lpt\u{b3}",
		"aux.old",
		"prn.tar.gz",
		"end.",
		"end ",
	] {
		assert!(store.create(name, &one).is_err(), "create {name:?}");
		assert!(store.rename("c", name).is_err(), "rename to {name:?}");
		assert!(store.rename(name, "new").is_err(), "rename {name:?}");
		assert!(store.read(name).is_err(), "read {name:?}");
		assert!(store.add(name, &one).is_err(), "add {name:?}");
		assert!(store.save(name, &one).is_err(), "save {name:?}");
		assert!(store.delete(name).is_err(), "delete {name:?}");
	}
	assert_eq!(tree(&dir), before);
}

#[test]
fn playlist_edges() {
	let dir = tmp("playlist_edges");
	let lists = dir.join("lists");
	let store = Store::new(&lists);
	let one = [dir.join("1.mp3")];
	store.create("mix", &one).unwrap();

	// The folder itself says whether it tells letter case apart. Where it
	// does, `Mix` can be a playlist of its own, and a rename onto it is
	// refused with both files left as they were.
	if !lists.join("MIX.m3u8").exists() {
		store.create("Mix", &[]).unwrap();
		let before = tree(&dir);
		assert!(store.rename("mix", "Mix").is_err());
		assert_eq!(tree(&dir), before);
		store.delete("Mix").unwrap();
	}
	// A rename that changes only the letter case works on every file system.
	store.rename("mix", "Mix").unwrap();
	assert_eq!(store.names().unwrap(), ["Mix"]);
	assert_eq!(store.read("Mix").unwrap(), one);

	#[cfg(unix)]
	{
		// A playlist that is a link is saved through the link. The link stays
		// a link, and the file it names holds the new list.
		let (real, link) = (dir.join("real.m3u8"), lists.join("link.m3u8"));
		fs::write(&real, "").unwrap();
		std::os::unix::fs::symlink(&real, &link).unwrap();
		store.save("link", &one).unwrap();
		assert!(link.is_symlink());
		let text = format!("{}\n", one[0].display());
		assert_eq!(fs::read_to_string(&real).unwrap(), text);
		// A relative entry of a linked playlist is relative to the file the
		// link names. A save through the link keeps it on the file beside
		// that one, and not on a path in the link's folder.
		let far = dir.join("far");
		fs::create_dir(&far).unwrap();
		fs::write(far.join("1.mp3"), "").unwrap();
		fs::write(far.join("far.m3u8"), "1.mp3\n").unwrap();
		std::os::unix::fs::symlink(far.join("far.m3u8"), lists.join("far.m3u8")).unwrap();
		store.save("far", &store.read("far").unwrap()).unwrap();
		let text = fs::read_to_string(far.join("far.m3u8")).unwrap();
		assert_eq!(
			fs::canonicalize(text.trim_end()).ok(),
			Some(fs::canonicalize(far.join("1.mp3")).unwrap())
		);
		// A link is a name of its own, even when it names another playlist's
		// file, so a rename onto that playlist is still refused.
		fs::remove_file(&link).unwrap();
		std::os::unix::fs::symlink(lists.join("Mix.m3u8"), &link).unwrap();
		let before = tree(&dir);
		assert!(store.rename("link", "Mix").is_err());
		assert_eq!(tree(&dir), before);
	}

	// A relative PATH comes back absolute, as a file and as a folder. The
	// tests run in the package's folder, so the fixture has a relative path.
	// A playlist's entries come back as they were read, `..` included.
	let hand = dir.join("hand.m3u8");
	fs::write(&hand, "../up.mp3\n").unwrap();
	let fixture = Path::new(common::FIXTURE);
	let given = [
		"tests/fixtures/quiet.mp3".into(),
		"tests/fixtures".into(),
		hand,
	];
	assert_eq!(
		model::queue(&given, None).unwrap(),
		[fixture, fixture, &dir.join("..").join("up.mp3")]
	);
}

#[test]
fn bad_paths() {
	let dir = tmp("bad_paths");
	let (lists, library) = (dir.join("lists"), dir.join("library"));
	// `both.mp3` is beside the playlist and under the library folder, and
	// `far.mp3` is under the library folder only. Neither holds audio.
	let [beside, shadowed, far] = [
		lists.join("both.mp3"),
		library.join("both.mp3"),
		library.join("far.mp3"),
	];
	for file in [&beside, &shadowed, &far] {
		fs::create_dir_all(file.parent().unwrap()).unwrap();
		fs::write(file, "not audio").unwrap();
	}
	// An absolute entry whose file is gone.
	let gone = dir.join("gone.mp3");
	let mix = lists.join("mix.m3u8");
	let text = format!("both.mp3\nfar.mp3\n{}\n", gone.display());
	fs::write(&mix, &text).unwrap();

	// With no library folder, `far.mp3` names no file. It keeps its path
	// beside the playlist, and the list is locked: an add is refused with
	// the reason, and nothing is written.
	let bare = Store::new(&lists);
	let nowhere = lists.join("far.mp3");
	assert_eq!(bare.read("mix").unwrap(), [&*beside, &*nowhere, &*gone]);
	let new = [dir.join("new.mp3")];
	let before = tree(&dir);
	let error = format!("{:#}", bare.add("mix", &new).unwrap_err());
	assert_eq!(error, "mix: locked, a relative entry names no file");
	assert_eq!(tree(&dir), before);

	// A relative entry is looked for beside the playlist first, and then
	// under the library folder. Through the store and as a PATH alike.
	let store = Store::new(&lists).library(Some(&library));
	let found = [&*beside, &*far, &*gone];
	assert_eq!(store.read("mix").unwrap(), found);
	assert_eq!(
		model::queue(std::slice::from_ref(&mix), Some(&library)).unwrap(),
		found
	);
	// A library folder with a relative path gives absolute entries, as its
	// search does. The tests run in the package's folder.
	let rel = dir.join("rel.m3u8");
	fs::write(&rel, "quiet.mp3\n").unwrap();
	assert_eq!(
		model::queue(&[rel], Some(Path::new("tests/fixtures"))).unwrap(),
		[Path::new(common::FIXTURE)]
	);

	// Every relative entry now names a file, so the list isn't locked. The
	// dead absolute path locks nothing. The add lands, and the entry found
	// under the library folder is written as an absolute line.
	store.add("mix", &new).unwrap();
	let lines: String = [&beside, &far, &gone, &new[0]]
		.map(|path| format!("{}\n", path.display()))
		.concat();
	assert_eq!(fs::read_to_string(&mix).unwrap(), lines);
	// The file holds no relative entry now, so the lock is gone without the
	// library folder too.
	bare.add("mix", &new).unwrap();

	// A track with no file at its path is missing, and a folder there is no
	// file. A file that is there is not missing, whether or not it holds
	// audio.
	assert!(Track::read(&gone).missing);
	assert!(Track::read(&library).missing);
	assert!(!Track::read(&far).missing);
	assert!(!Track::read(Path::new(common::FIXTURE)).missing);
}
