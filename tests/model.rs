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
use vibez::model::tags::{self, Field, Tags};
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

#[test]
fn search_rules() {
	let dir = tmp("search_rules");
	let music = dir.join("music");
	for file in [
		"music/.mp3",
		"music/._track.mp3",
		"music/.hidden/in.mp3",
		"music/10 x.mp3",
		"music/9 x.mp3",
		"music/B.mp3",
		"music/a/1.mp3",
		"music/a b.mp3",
		"far/real.mp3",
	] {
		let file = dir.join(file);
		fs::create_dir_all(file.parent().unwrap()).unwrap();
		fs::write(file, "").unwrap();
	}
	// A name that starts with a period and has no other period has no
	// extension, so `.mp3` isn't taken. Hidden files and folders are searched
	// like any other. The paths sort name by name in byte order: `10` comes
	// before `9`, uppercase before lowercase, and a folder's contents sit at
	// the folder's name's place. So `a/1.mp3` comes before `a b.mp3`, where a
	// sort of each whole path as text would put the space first.
	// Only Unix adds the link, so elsewhere the `mut` is unused and the
	// `vec!` could be an array.
	#[cfg_attr(not(unix), allow(unused_mut, clippy::useless_vec))]
	let mut found = vec![
		"._track.mp3",
		".hidden/in.mp3",
		"10 x.mp3",
		"9 x.mp3",
		"B.mp3",
		"a/1.mp3",
		"a b.mp3",
	];
	// A link to a file is taken under the link's own name. A link to a folder
	// below the one searched isn't followed, so nothing under it is listed.
	#[cfg(unix)]
	{
		use std::os::unix::fs::symlink;
		symlink(dir.join("far"), music.join("z far")).unwrap();
		symlink(dir.join("far/real.mp3"), music.join("z link.mp3")).unwrap();
		found.push("z link.mp3");
	}
	let under = |root: &Path| found.iter().map(|name| root.join(name)).collect::<Vec<_>>();
	assert_eq!(model::search(&music).unwrap(), under(&music));

	// A folder given as the PATH is followed even when it is a link, and the
	// link's name stays in each path.
	#[cfg(unix)]
	{
		let door = dir.join("door");
		std::os::unix::fs::symlink(&music, &door).unwrap();
		assert_eq!(model::search(&door).unwrap(), under(&door));
	}
}

#[test]
fn relative_folder() {
	// The tests run in the package's folder, so the fixtures have a relative
	// path. A search of it gives absolute paths, and so does the library
	// folder's search when the queue comes from somewhere else.
	let (rel, fixture) = (Path::new("tests/fixtures"), PathBuf::from(common::FIXTURE));
	assert_eq!(model::search(rel).unwrap(), [&*fixture]);
	let (queue, library, _) =
		model::pick(std::slice::from_ref(&fixture), None, Some(rel), false).unwrap();
	assert_eq!(queue, [&*fixture]);
	assert_eq!(library, Some(vec![fixture]));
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

#[test]
fn bad_paths_model() {
	let dir = tmp("bad_paths_model");
	let (lists, library) = (dir.join("lists"), dir.join("library"));
	let far = library.join("far.mp3");
	for dir in [&lists, &library] {
		fs::create_dir_all(dir).unwrap();
	}
	fs::write(&far, "").unwrap();
	fs::write(lists.join("mix.m3u8"), "far.mp3\n").unwrap();

	// The playlist `--playlist` names is read with the library folder too, so
	// a relative entry with no file beside the playlist is found under it.
	// With no library folder the entry keeps its path beside the playlist.
	let pick = |library| {
		let (queue, library, _) = model::pick(&[], Some((&lists, "mix")), library, false).unwrap();
		(queue, library)
	};
	assert_eq!(pick(Some(&*library)), (vec![far.clone()], Some(vec![far])));
	assert_eq!(pick(None), (vec![lists.join("far.mp3")], None));
}

// File modes are Unix's, and root reads past them, so this needs Unix and a
// user who isn't root.
#[cfg(unix)]
#[test]
fn default_unreadable() {
	use std::os::unix::fs::PermissionsExt;
	use vibez::config::{self, Settings};
	let dir = tmp("default_unreadable");
	let (music, lists) = (dir.join("home/Music"), dir.join("lists"));
	let fixture = PathBuf::from(common::FIXTURE);
	for dir in [&music, &lists] {
		fs::create_dir_all(dir).unwrap();
	}
	fs::write(lists.join("mix.m3u8"), format!("{}\n", fixture.display())).unwrap();
	let mode = |mode| fs::set_permissions(&music, fs::Permissions::from_mode(mode)).unwrap();
	mode(0o000);
	let Err(denied) = fs::read_dir(&music) else {
		mode(0o755);
		return;
	};

	// No settings file names a library here, so the settling step takes the
	// home folder's `Music` and marks it as the default. It never reads the
	// folder.
	let library = config::settle(Settings::default(), Some(&dir.join("home"))).library;
	let start = |paths: &[PathBuf], playlist, defaulted| {
		model::pick(paths, playlist, library.path.as_deref(), defaulted)
	};
	let paths = std::slice::from_ref(&fixture);
	let starts = [
		start(&[], None, library.defaulted),
		start(paths, None, library.defaulted),
		start(&[], Some((&lists, "mix")), library.defaulted),
	];
	// The same folder as a path the settings file wrote.
	let written = start(&[], None, false);
	// The mode goes back before anything can fail, so the next run can
	// clear the folder.
	mode(0o755);
	assert_eq!(library.path.as_deref(), Some(&*music));
	assert!(library.defaulted);

	// vibez starts all three ways: with nothing, with a PATH, and with
	// `--playlist`. The first has an empty queue. None has a library, and
	// each hands back the system's reason and the folder for the alert.
	let queues = [vec![], vec![fixture.clone()], vec![fixture.clone()]];
	for (start, queue) in starts.into_iter().zip(queues) {
		let (queued, files, fault) = start.unwrap();
		assert_eq!((queued, files), (queue, None));
		let fault = fault.expect("no fault for the alert");
		assert_eq!(fault.why, denied.to_string());
		assert_eq!(fault.name, music.display().to_string());
	}

	// A written path that can't be read is still an error that names it,
	// when the queue comes from it.
	let error = format!("{:#}", written.unwrap_err());
	assert_eq!(error, format!("{}: {denied}", music.display()));
}

#[test]
fn library_file() {
	let dir = tmp("library_file");
	let (lists, fixture) = (dir.join("lists"), PathBuf::from(common::FIXTURE));
	let line = format!("{}\n", fixture.display());
	fs::create_dir_all(&lists).unwrap();
	fs::write(lists.join("mix.m3u8"), &line).unwrap();
	// A track and a playlist file, each written as `[library] path`. A
	// library is a folder, so neither one is queued as a PATH would be.
	let (track, list) = (dir.join("one.mp3"), dir.join("list.m3u8"));
	fs::copy(&fixture, &track).unwrap();
	fs::write(&list, &line).unwrap();

	for file in [&track, &list] {
		// With no PATH and no playlist the queue would come from the
		// library, so vibez doesn't start.
		let error = model::pick(&[], None, Some(file), false).unwrap_err();
		let text = format!("{}: not a folder", file.display());
		assert_eq!(format!("{error:#}"), text);

		// With either one vibez starts, and it has no library.
		let paths = std::slice::from_ref(&fixture);
		for (paths, playlist) in [(paths, None), (&[][..], Some((&*lists, "mix")))] {
			let (queue, library, fault) = model::pick(paths, playlist, Some(file), false).unwrap();
			assert_eq!((queue, library), (vec![fixture.clone()], None));
			assert!(fault.is_none());
		}
	}
}

// A named pipe. The system's `mkfifo` makes it, because Rust's standard
// library makes none.
#[cfg(unix)]
fn pipe(path: &Path) {
	let made = std::process::Command::new("mkfifo").arg(path).status();
	assert!(made.unwrap().success(), "mkfifo {}", path.display());
}

// What `read` gives, run on a thread of its own and waited for. An open of a
// pipe that nothing writes to never returns, so a read that opens one fails
// the test here in place of hanging it.
#[cfg(unix)]
#[track_caller]
fn within<T: Send + 'static>(read: impl FnOnce() -> T + Send + 'static) -> T {
	let (answer, waits) = std::sync::mpsc::channel();
	std::thread::spawn(move || answer.send(read()));
	let wait = std::time::Duration::from_secs(5);
	waits.recv_timeout(wait).expect("the read never returned")
}

// The pipes need `mkfifo`, and `/dev/null` is Unix's too.
#[cfg(unix)]
#[test]
fn path_not_file() {
	let dir = tmp("path_not_file");
	let file = dir.join("a.mp3");
	fs::write(&file, "").unwrap();
	// The second pipe has a playlist file's name. Taken as one, it would be
	// read for its entries, and that read never returns.
	let pipes = [dir.join("pipe.mp3"), dir.join("pipe.m3u8")];
	pipes.iter().for_each(|path| pipe(path));

	// A PATH that is neither a file nor a folder is refused with an error
	// that names it, by the queue and by `--new` and `--add` alike. A file
	// given with it changes nothing.
	for path in pipes.into_iter().chain(["/dev/null".into()]) {
		let reason = format!("{}: not a file or a folder", path.display());
		for strict in [false, true] {
			let given = [file.clone(), path.clone()];
			let taken = within(move || match strict {
				true => model::unlocked(&given, None),
				false => model::queue(&given, None),
			});
			assert_eq!(format!("{:#}", taken.unwrap_err()), reason);
		}
	}

	// A folder's search skips them, so the folder that holds the pipes still
	// gives its one audio file.
	assert_eq!(model::queue(&[dir], None).unwrap(), [file]);
}

#[cfg(unix)]
#[test]
fn tags_not_file() {
	// A playlist written by hand can still hold a pipe. Neither tag read
	// opens it, so each returns at once with what it gives for a folder: the
	// row shows the file's name and is missing, and the full tags are
	// read-only with no file.
	let dir = tmp("tags_not_file");
	let path = dir.join("pipe.mp3");
	pipe(&path);
	let (row, full) = (path.clone(), path.clone());
	let track = within(move || Track::read(&row));
	let sheet = within(move || Tags::read(&full));
	assert!(track.missing);
	assert_eq!(track.title, "pipe.mp3");
	assert_eq!(sheet.locked.as_deref(), Some(tags::NO_FILE));
	// Past the path and the name, a folder's reads give the same.
	let folder = Track {
		path: path.clone(),
		title: "pipe.mp3".into(),
		..Track::read(&dir)
	};
	assert_eq!(track, folder);
	let folder = Tags {
		path,
		..Tags::read(&dir)
	};
	assert_eq!(sheet, folder);
}

#[cfg(unix)]
#[test]
fn rename_second_link() {
	use std::os::unix::fs::symlink;
	let dir = tmp("rename_second_link");
	let (lists, real) = (dir.join("lists"), dir.join("real.m3u8"));
	let store = Store::new(&lists);
	fs::create_dir(&lists).unwrap();
	fs::write(&real, "").unwrap();
	symlink(&real, lists.join("one.m3u8")).unwrap();

	// Another letter case of a link's own name is that link, so the rename
	// works on every file system, as it does for a plain file.
	store.rename("one", "One").unwrap();
	assert_eq!(store.names().unwrap(), ["One"]);

	// A second link to the same file is a playlist of its own. A rename onto
	// it is refused from either side, and both links stay.
	symlink(&real, lists.join("two.m3u8")).unwrap();
	let before = tree(&dir);
	assert!(store.rename("One", "two").is_err());
	assert!(store.rename("two", "One").is_err());
	// Where the folder ignores letter case, `ONE` names the first link, and
	// it is no spelling of the second.
	if lists.join("ONE.m3u8").exists() {
		assert!(store.rename("two", "ONE").is_err());
	}
	assert_eq!(tree(&dir), before);
	assert_eq!(store.names().unwrap(), ["One", "two"]);
}

#[cfg(unix)]
#[test]
fn case_rename_link() {
	use std::os::unix::fs::symlink;
	let dir = tmp("case_rename_link");
	let (lists, real) = (dir.join("lists"), dir.join("real.m3u8"));
	let store = Store::new(&lists);
	fs::create_dir(&lists).unwrap();
	fs::write(&real, "").unwrap();
	let link = |name: &str| symlink(&real, lists.join(name)).unwrap();
	link("one.m3u8");
	// A name has another letter case only where the folder ignores it, and
	// the folder itself says whether it does.
	if !lists.join("ONE.m3u8").exists() {
		return;
	}
	let taken = |from: &str, to: &str| {
		let refused = store.rename(from, to).unwrap_err();
		let name = refused.downcast_ref::<playlist::BadName>();
		assert_eq!(name.map(|name| name.why), Some("already exists"));
	};

	// A second link that reads like the playlist's own is another entry of
	// the folder, and another letter case of the playlist's name is not. So
	// the rename works beside a link that is no playlist.
	link("notes.txt");
	store.rename("one", "One").unwrap();
	assert_eq!(store.names().unwrap(), ["One"]);
	// It works beside a link that is a playlist too, and that one is still
	// no name the first can take.
	link("two.m3u8");
	store.rename("One", "ONE").unwrap();
	assert_eq!(store.names().unwrap(), ["ONE", "two"]);
	taken("ONE", "two");

	// A hard link to the link is a second entry with the first one's
	// identity, so the two can't be told apart by it. Neither takes the
	// other's name, and another letter case of either is refused, as every
	// such rename beside a second link was before.
	fs::hard_link(lists.join("ONE.m3u8"), lists.join("hard.m3u8")).unwrap();
	let before = tree(&dir);
	taken("ONE", "hard");
	taken("hard", "ONE");
	taken("ONE", "one");
	taken("hard", "Hard");
	assert_eq!(tree(&dir), before);
	assert_eq!(store.names().unwrap(), ["ONE", "hard", "two"]);
}

#[test]
fn rename_spare_name() {
	let dir = tmp("rename_spare_name");
	let lists = dir.join("lists");
	let store = Store::new(&lists);
	store.create("mix", &[dir.join("1.mp3")]).unwrap();
	// A name has another letter case only where the folder ignores it, and
	// the folder itself says whether it does.
	if !lists.join("MIX.m3u8").exists() {
		return;
	}
	// A rename to another letter case goes by way of a spare name. A file
	// that has the first spare name can be a playlist an earlier rename left
	// there, so the rename steps past it and leaves it as it was. Nothing
	// stays under the spare name the rename took.
	let (spare, list) = (lists.join(".vibez-rename-0.tmp"), lists.join("Mix.m3u8"));
	let text = fs::read(lists.join("mix.m3u8")).unwrap();
	fs::write(&spare, "kept").unwrap();
	store.rename("mix", "Mix").unwrap();
	assert_eq!(tree(&lists), [(spare, b"kept".to_vec()), (list, text)]);
}

#[test]
fn lend_unreadable() {
	let dir = tmp("lend_unreadable");
	let lists = dir.join("lists");
	let store = Store::new(&lists);
	let (there, gone) = (dir.join("there.mp3"), dir.join("gone.mp3"));
	fs::write(&there, "").unwrap();

	// A list that reads and isn't locked lends a track with no file, because
	// a dead absolute path locks nothing.
	store.create("mix", &[there.clone(), gone.clone()]).unwrap();
	store.lends("mix", &gone).unwrap();

	// A list that can't be read can't say it isn't locked, so it lends no
	// track without a file. The reason is the read's own, which names the
	// file. A list that is gone lends none either.
	let mix = lists.join("mix.m3u8");
	fs::write(&mix, b"caf\xe9.mp3\n").unwrap();
	let error = format!("{:#}", store.lends("mix", &gone).unwrap_err());
	assert!(error.contains(&mix.display().to_string()), "{error}");
	assert!(store.lends("nope", &gone).is_err());

	// A track whose file is there goes on, whatever its list.
	store.lends("mix", &there).unwrap();
	store.lends("nope", &there).unwrap();
}

// ID3v2.4.0-structure §6.2, Synchsafe integers. Seven bits to a byte.
fn synchsafe(n: usize) -> [u8; 4] {
	assert!(n < 1 << 28);
	[n >> 21, n >> 14, n >> 7, n].map(|bits| (bits & 0x7f) as u8)
}

// One frame of a tag of `version`. ID3v2.2.0 §3.2, ID3v2 frames overview: a
// three character ID and a three byte size. ID3v2.3 §3.3, ID3v2 frame
// overview: a four character ID, a four byte size, and two flag bytes.
// ID3v2.4.0-structure §4, ID3v2 frame overview: the same with a synchsafe
// size.
fn frame(version: u8, id: &str, body: &[u8]) -> Vec<u8> {
	let size = u32::try_from(body.len()).unwrap().to_be_bytes();
	match version {
		2 => [id.as_bytes(), &size[1..], body].concat(),
		3 => [id.as_bytes(), &size, &[0, 0], body].concat(),
		_ => [id.as_bytes(), &synchsafe(body.len()), &[0, 0], body].concat(),
	}
}

// ID3v2.3 §4.2, Text information frames. The body is an encoding byte, $00
// for ISO-8859-1, and then the text.
fn text(version: u8, id: &str, value: &str) -> Vec<u8> {
	assert!(value.is_ascii());
	frame(version, id, &[&[0], value.as_bytes()].concat())
}

// ID3v2.3 §4.11, Comments. The body is an encoding byte, a three character
// language, the description and $00, and the text. ID3v2.2.0 §4.11 gives
// `COM` the same body.
fn comment(version: u8, language: &str, description: &str, value: &str) -> Vec<u8> {
	let id = if version == 2 { "COM" } else { "COMM" };
	let body = [
		&[0],
		language.as_bytes(),
		description.as_bytes(),
		&[0],
		value.as_bytes(),
	];
	frame(version, id, &body.concat())
}

// ID3v2.3 §4.15, Attached picture. The body is an encoding byte, the MIME
// type and $00, the picture type ($03 is the front cover), the description
// and $00, and the picture's bytes. ID3v2.2.0 §4.15 gives `PIC` a three
// character image format in place of the MIME type.
fn picture(version: u8, data: &[u8]) -> Vec<u8> {
	match version {
		2 => frame(2, "PIC", &[b"\0PNG\x03\0", data].concat()),
		_ => frame(version, "APIC", &[b"\0image/png\0\x03\0", data].concat()),
	}
}

// ID3v2.3 §3.1, ID3v2 header. It is "ID3", the version, a flags byte, and
// the size of what follows as a synchsafe integer.
fn id3(version: u8, flags: u8, frames: &[u8]) -> Vec<u8> {
	[
		b"ID3",
		&[version, 0, flags][..],
		&synchsafe(frames.len()),
		frames,
	]
	.concat()
}

// ID3v2.3 §5, The unsynchronisation scheme. A $00 byte goes in after each
// $FF byte that a $00 byte or a byte from $E0 up follows.
fn unsync(data: &[u8]) -> Vec<u8> {
	let mut out = Vec::new();
	for (at, byte) in data.iter().enumerate() {
		out.push(*byte);
		if *byte == 0xff
			&& data
				.get(at + 1)
				.is_none_or(|next| *next == 0 || *next >= 0xe0)
		{
			out.push(0);
		}
	}
	out
}

// Writes `tag`, the fixture's audio, and `tail` as one file.
fn mp3(file: PathBuf, tag: &[u8], tail: &[u8]) -> PathBuf {
	let audio = fs::read(common::FIXTURE).unwrap();
	fs::write(&file, [tag, &audio, tail].concat()).unwrap();
	file
}

// The frames of a tag that holds the ten fields and frames outside them, in
// the form `version` gives each. A few bytes stand in for the picture.
const PICTURE: &[u8] = b"\x89PNG stand-in";
fn rich(version: u8) -> Vec<u8> {
	let v = version;
	[
		text(v, "TIT2", "a title"),
		text(v, "TPE1", "an artist"),
		text(v, "TALB", "an album"),
		text(v, "TPE2", "a band"),
		text(v, "TRCK", "3/12"),
		text(v, "TPOS", "1/2"),
		// ID3v2.3 §4.2.1, Text information frames - details. `TYER` is the
		// year, and `(17)` is genre 17 of ID3v1, which Appendix A names
		// Rock. ID3v2.4.0-frames §4.2.5 has the year in `TDRC`.
		match v {
			3 => text(v, "TYER", "1999"),
			_ => text(v, "TDRC", "1999"),
		},
		match v {
			3 => text(v, "TCON", "(17)"),
			_ => text(v, "TCON", "Rock"),
		},
		text(v, "TCOM", "a composer"),
		comment(v, "eng", "", "a comment"),
		text(v, "TLEN", "1000"),
		// ID3v2.3 §4.2.2, User defined text information frame. The body is
		// an encoding byte, the description and $00, and the value.
		frame(v, "TXXX", b"\0note\0one"),
		// ID3v2.3 §4.3.1, URL link frames - details. The body is the URL.
		frame(v, "WOAR", b"http://example.com/a"),
		comment(v, "eng", "liner", "described"),
		comment(v, "deu", "", "zweiter"),
		// ID3v2.3 §4.28, Private frame. The body is an owner, $00, and
		// bytes of the owner's own.
		frame(v, "PRIV", b"com.example\0\x01\x02\xff\x03"),
		picture(v, PICTURE),
	]
	.concat()
}

// Writes each file that was read-only while a save put every frame through
// the tag reader, and gives them. A save copies each frame it doesn't edit,
// so they can all be edited.
fn editable(dir: &Path) -> Vec<PathBuf> {
	let title = |v: u8| text(v, "TIT2", "a title");
	// ID3v2.4.0-frames §4.5, Event timing codes. The body is a time stamp
	// format ($02 is milliseconds), then an event type ($03 is the start of
	// the main part) and its time as four bytes. The reader has no form for
	// this frame.
	let etco = frame(4, "ETCO", b"\x02\x03\0\0\0\x10");
	// ID3v2.4.0-structure §3.1, ID3v2 header, flag bit 7: every frame of the
	// tag is unsynchronised. §6.1, The unsynchronisation scheme, is the
	// scheme of ID3v2.3 §5, applied to each frame's body.
	let body = [b"\0image/png\0\x03\0", SYNC].concat();
	let apic = frame(4, "APIC", &unsync(&body));
	// The repeats are ones the reader folds: two artist pages, two buying
	// pages, two user texts of one description, two comments of one
	// language and description, and two artists. ID3v2.3 §3.3 wants a
	// frame to hold a byte at least, and `TIT3` holds none.
	let repeats = [
		title(3),
		frame(3, "WOAR", b"http://example.com/a"),
		frame(3, "WOAR", b"http://example.com/b"),
		frame(3, "WCOM", b"http://example.com/buy-a"),
		frame(3, "WCOM", b"http://example.com/buy-b"),
		frame(3, "TXXX", b"\0note\0one"),
		frame(3, "TXXX", b"\0note\0two"),
		comment(3, "eng", "", "first comment"),
		comment(3, "eng", "", "second comment"),
		text(3, "TPE1", "artist a"),
		text(3, "TPE1", "artist b"),
		frame(3, "TIT3", b""),
		text(3, "TALB", "an album"),
	];
	// ID3v2.3 §3.2, ID3v2 extended header. It is its size, which is 6 and
	// leaves its own four bytes out, two flag bytes, and the size of the
	// padding. The tag's size counts it.
	let extended = [&[0, 0, 0, 6, 0, 0, 0, 0, 0, 0][..], &title(3)].concat();
	let people = frame(3, "IPLS", b"\0producer\0a\0engineer");
	let junk = frame(3, "WOAR", b"http://example.com/a\0junk");
	let jpg = frame(3, "APIC", b"\0image/jpg\0\x03\0\xff\xd8\xff\xe0JFIF");
	let file = |name: &str, tag: &[u8]| mp3(dir.join(name), tag, b"");
	vec![
		file("etco.mp3", &id3(4, 0, &[title(4), etco].concat())),
		// ID3v2.4.0-frames §4.2.5 brought `TSOP` and `TDRC` in, and here a
		// v2.3 tag holds them.
		file(
			"sort.mp3",
			&id3(3, 0, &[title(3), text(3, "TSOP", "sort")].concat()),
		),
		file(
			"month.mp3",
			&id3(3, 0, &[title(3), text(3, "TDRC", "2005-06")].concat()),
		),
		// ID3v2.2.0 §4.2.1: `TDA` is a date as DDMM. The reader's table of
		// newer names has no `TDA`.
		file(
			"tda.mp3",
			&id3(
				2,
				0,
				&[text(2, "TT2", "a title"), text(2, "TDA", "2506")].concat(),
			),
		),
		file("unsync4.mp3", &id3(4, 0x80, &[title(4), apic].concat())),
		file("repeats.mp3", &id3(3, 0, &repeats.concat())),
		// The reader changes each of these frames as it reads, and only the
		// frame's bytes show it. ID3v2.4.0-structure §4, ID3v2 frame
		// overview, has no timestamp of the form `2005-6-7`, and the reader
		// keeps `2005-06` of it. ID3v2.3 §4.4, Involved people list, holds
		// its strings in pairs, and the reader drops a last string that has
		// no partner. §4.3, URL link frames: the reader drops what follows a
		// $00 inside a URL. §4.15, Attached picture: the reader takes the
		// MIME type `image/jpg` for `image/jpeg`.
		file(
			"day.mp3",
			&id3(4, 0, &[title(4), text(4, "TDRC", "2005-6-7")].concat()),
		),
		file("people.mp3", &id3(3, 0, &[title(3), people].concat())),
		file("junk.mp3", &id3(3, 0, &[title(3), junk].concat())),
		file("jpg.mp3", &id3(3, 0, &[title(3), jpg].concat())),
		// ID3v2.3 §4.2.1, Text information frames - details. `TORY` is a
		// year, and the reader drops one that is no number.
		file(
			"cover.mp3",
			&id3(
				3,
				0,
				&[
					title(3),
					text(3, "TYER", "1999-06-25"),
					text(3, "TORY", "n/a"),
				]
				.concat(),
			),
		),
		// A tag behind leading zeros.
		file("zeros.mp3", &[&[0; 16][..], &id3(3, 0, &title(3))].concat()),
		file("extended.mp3", &id3(3, 0x40, &extended)),
	]
}

// Writes each file that can't be saved, and gives each with the reason it
// reads with. One path has no file. It writes the files of `editable` too.
fn refused(dir: &Path) -> Vec<(PathBuf, String)> {
	editable(dir);
	let title = |v: u8| text(v, "TIT2", "a title");

	// A WAV file as `tests/player.rs` builds one, with the tag in an `id3 `
	// chunk after the audio. A chunk is a four character name, its size as
	// four bytes, low byte first, and its body.
	let tag = id3(3, 0, &[title(3), text(3, "TPE1", "an artist")].concat());
	let size = |n: usize| u32::try_from(n).unwrap().to_le_bytes();
	let wav = [
		b"RIFF",
		&size(36 + 800 + 8 + tag.len())[..],
		b"WAVEfmt ",
		// The format chunk's size, then PCM, and one channel.
		&16u32.to_le_bytes(),
		&1u16.to_le_bytes(),
		&1u16.to_le_bytes(),
		&8000u32.to_le_bytes(),
		// Bytes a second, bytes a sample, and bits a sample.
		&16000u32.to_le_bytes(),
		&2u16.to_le_bytes(),
		&16u16.to_le_bytes(),
		b"data",
		&size(800),
		&[0; 800],
		b"id3 ",
		&size(tag.len()),
		&tag,
	]
	.concat();
	fs::write(dir.join("not.wav"), wav).unwrap();
	// Text under an mp3's name holds no audio.
	fs::write(dir.join("text.mp3"), "not audio\n".repeat(400)).unwrap();

	// Four frames of audio, 104 bytes in all. No document among this repo's
	// sources holds the frame header, so it is as the reader's
	// `mpeg/header.rs` takes it: eleven set bits, MPEG-2, layer III, and no
	// checksum, then bitrate 1 of its table, 8 kbit/s, and sample rate 0,
	// 22050 Hz, then one channel. By the reader's sum such a frame is
	// 576 * 8 * 125 / 22050 bytes, which is 26.
	let sound = [&[0xff, 0xf3, 0x10, 0xc0][..], &[0; 22]].concat().repeat(4);
	// The tag's last frame holds "TAG" 24 bytes before the tag ends, which
	// is 128 bytes before the file ends. The reader takes the file's last
	// 128 bytes for an ID3v1 tag, and that one starts inside the ID3v2 tag.
	let private = frame(3, "PRIV", &[&b"o\0TAG"[..], &[b'x'; 21]].concat());
	let tiny = [id3(3, 0, &[title(3), private].concat()), sound].concat();
	fs::write(dir.join("tiny.mp3"), tiny).unwrap();
	let file = |name: &str, tag: &[u8]| mp3(dir.join(name), tag, b"");
	vec![
		(dir.join("not.wav"), tags::NOT_MP3.into()),
		(dir.join("text.mp3"), tags::UNREADABLE.into()),
		// No document gives a version 5, so the tag can't be read.
		(
			file("v5.mp3", &id3(5, 0, &title(4))),
			tags::UNREADABLE.into(),
		),
		(dir.join("gone.mp3"), tags::NO_FILE.into()),
		(
			file(
				"two.mp3",
				&[
					id3(3, 0, &title(3)),
					id3(3, 0, &text(3, "TPE1", "an artist")),
				]
				.concat(),
			),
			tags::TWO_TAGS.into(),
		),
		// ID3v2.4.0-structure §4, ID3v2 frame overview, lists the forms of a
		// timestamp, and this date is outside them. The reader's read of the
		// whole file fails on it, and its relaxed mode leaves the frame out.
		(
			file(
				"remaster.mp3",
				&id3(
					4,
					0,
					&[title(4), text(4, "TDRC", "2005 (remaster)")].concat(),
				),
			),
			tags::UNREADABLE.into(),
		),
		(dir.join("tiny.mp3"), tags::UNREADABLE.into()),
		// ID3v2.3 §3.1, ID3v2 header, gives flag bit 4 no meaning, and a tag
		// with such a flag set might not be readable.
		(
			file("bit4.mp3", &id3(3, 0x10, &title(3))),
			tags::AUDIO_CHANGED.into(),
		),
		// A tag behind bytes other than $00. The reader finds it there, and
		// the model reads no tag, so a save would put a second tag in front
		// of this one.
		(
			file(
				"behind.mp3",
				&[&[b'x'; 16][..], &id3(3, 0, &title(3))].concat(),
			),
			tags::UNREADABLE.into(),
		),
		// ID3v2.4.0-structure §3.4, ID3v2 footer. Flag bit 4 says a footer
		// follows the frames, and it starts with "3DI". This tag sets the flag
		// and has no footer, so the ten bytes after its frames are the
		// audio's.
		(
			file("nofooter.mp3", &id3(4, 0x10, &title(4))),
			tags::UNREADABLE.into(),
		),
	]
}

// A picture with the two bytes unsynchronisation has to break up.
const SYNC: &[u8] = b"\x89PNG \xff\x00 end";

#[test]
fn tag_sheet() {
	let dir = tmp("tag_sheet");
	let values = |tags: &Tags| Field::ALL.map(|field| tags.field(field).text.clone());
	let names = |tags: &Tags| {
		tags.rows
			.iter()
			.map(|row| row.name.clone())
			.collect::<Vec<_>>()
	};

	// A v2.3 tag and a v2.4 tag read alike: the ten fields, then every other
	// frame as a row, and both can be edited.
	for version in [3, 4] {
		let file = mp3(
			dir.join(format!("rich{version}.mp3")),
			&id3(version, 0, &rich(version)),
			b"",
		);
		let read = Tags::read(&file);
		assert_eq!(read.path, file);
		assert_eq!(read.locked, None, "v2.{version}");
		assert_eq!(
			values(&read),
			[
				"a title",
				"an artist",
				"an album",
				"a band",
				"3/12",
				"1/2",
				"1999",
				"Rock",
				"a composer",
				"a comment"
			]
		);
		assert!(read.fields.iter().all(|value| value.locked.is_none()));
		let rows: Vec<_> = read
			.rows
			.iter()
			.map(|row| (&row.name[..], &row.text[..]))
			.collect();
		let size = format!("image/png, {} bytes", PICTURE.len());
		assert_eq!(
			rows,
			[
				("TLEN", "1000"),
				("TXXX", "note: one"),
				("WOAR", "http://example.com/a"),
				("COMM", "eng liner: described"),
				("COMM", "deu: zweiter"),
				("PRIV", "com.example"),
				("APIC", &size[..]),
			]
		);
		// The picture's bytes stay in the file.
		assert!(!format!("{read:?}").contains("stand-in"));
		assert_eq!(read.format, format!("mp3, ID3v2.{version}"));
		// The fixture is one second of audio.
		let length = read.length.as_secs_f64();
		assert!((0.9..=1.2).contains(&length), "length {length}");
	}

	// A file with no tag has empty fields and can be edited.
	let bare = Tags::read(Path::new(common::FIXTURE));
	assert!(values(&bare).iter().all(String::is_empty) && bare.rows.is_empty());
	assert_eq!((bare.locked, &bare.format[..]), (None, "mp3"));

	// A v2.3 tag with its genre as a name and with UTF-8 text ($03), which
	// ID3v2.3 §3.3 doesn't have, reads and can be edited.
	let artist = frame(3, "TPE1", b"\x03an artist");
	let remix = [text(3, "TIT2", "a title"), text(3, "TCON", "Remix"), artist].concat();
	let read = Tags::read(&mp3(dir.join("remix.mp3"), &id3(3, 0, &remix), b""));
	assert_eq!(read.locked, None);
	assert_eq!(read.field(Field::Genre).text, "Remix");
	assert_eq!(read.field(Field::Artist).text, "an artist");

	// A v2.3 tag that is unsynchronised as a whole is saved plain, and
	// nothing in it changes.
	let plain = [text(3, "TIT2", "a title"), picture(3, SYNC)].concat();
	let read = Tags::read(&mp3(
		dir.join("unsync3.mp3"),
		&id3(3, 0x80, &unsync(&plain)),
		b"",
	));
	assert_eq!(read.locked, None);
	assert_eq!(read.field(Field::Title).text, "a title");
	assert_eq!(names(&read), ["APIC"]);

	// Every frame of this v2.2 tag has a newer name.
	let old = [
		text(2, "TT2", "a title"),
		text(2, "TP1", "an artist"),
		text(2, "TRK", "3/9"),
		text(2, "TYE", "1999"),
		comment(2, "eng", "", "a comment"),
		picture(2, PICTURE),
	]
	.concat();
	let read = Tags::read(&mp3(dir.join("old.mp3"), &id3(2, 0, &old), b""));
	assert_eq!(read.locked, None);
	assert_eq!(read.format, "mp3, ID3v2.2");
	assert_eq!(
		values(&read),
		[
			"a title",
			"an artist",
			"",
			"",
			"3/9",
			"",
			"1999",
			"",
			"",
			"a comment"
		]
	);
	assert_eq!(names(&read), ["APIC"]);

	// ID3v2.4.0-frames §4.2, Text information frames. $00 separates the
	// values of a text frame. Such a field, and one with a line break, shows
	// as one line and can't be edited. The file still can.
	let many = [text(3, "TPE1", "one\0two"), text(3, "TCOM", "one\ntwo")].concat();
	let read = Tags::read(&mp3(dir.join("many.mp3"), &id3(3, 0, &many), b""));
	assert_eq!(read.locked, None);
	let artist = read.field(Field::Artist);
	assert_eq!(
		(&artist.text[..], artist.locked),
		("one / two", Some(tags::SEVERAL))
	);
	let composer = read.field(Field::Composer);
	assert_eq!(
		(&composer.text[..], composer.locked),
		("one two", Some(tags::LINE_BREAK))
	);
	assert_eq!(read.field(Field::Title).locked, None);

	// Each file that can't be saved reads with its own reason.
	for (file, reason) in refused(&dir) {
		let read = Tags::read(&file);
		assert_eq!(read.locked, Some(reason), "{}", file.display());
	}
	// What can be read of such a file still shows.
	let wav = Tags::read(&dir.join("not.wav"));
	assert_eq!(wav.format, "wav");
	assert_eq!(values(&wav)[..2], ["a title", "an artist"]);
	assert_eq!(Tags::read(&dir.join("sort.mp3")).rows[0].name, "TSOP");
	// A tag the reader reads in part shows that part. So does a tag behind
	// $00 bytes, and a tag that an ID3v1 tag starts inside.
	for name in ["remaster.mp3", "zeros.mp3", "tiny.mp3"] {
		let read = Tags::read(&dir.join(name));
		assert_eq!(read.field(Field::Title).text, "a title", "{name}");
	}
	// A tag the model can't walk shows as the reader gives it.
	let behind = Tags::read(&dir.join("behind.mp3"));
	assert_eq!(behind.field(Field::Title).text, "a title");
	assert_eq!(
		Tags::read(&dir.join("gone.mp3")).fields,
		<[tags::Value; 10]>::default()
	);
}

// An ID3v2 tag as `laid` reads it.
struct Laid {
	version: u8,
	// Where the tag ends in the file, its footer included.
	end: usize,
	// Each frame: its ID, the rest of its header, which is its size and in
	// v2.3 and v2.4 its two flag bytes, and its body.
	frames: Vec<(String, Vec<u8>, Vec<u8>)>,
	// The bytes between the last frame and the tag's end or its footer.
	padding: Vec<u8>,
}

// Walks the ID3v2 tag at the start of `bytes`, as ID3v2.2.0 §3.1 and §3.2,
// ID3v2.3 §3.1 and §3.3, and ID3v2.4.0-structure §3.1 and §4 lay it out.
// The code under test has a walker of its own, and neither calls the other.
// The tag is in the form a save writes. Its header has neither flag bit 7,
// for a tag that is unsynchronised as a whole, nor flag bit 6, which is the
// compression of v2.2 and the extended header of the other two. Its size is
// a synchsafe integer, as ID3v2.4.0-structure §6.2 has it, and so is the
// size of each frame of a v2.4 tag. ID3v2.4.0-structure §3.4, ID3v2 footer:
// flag bit 4 of a v2.4 tag says ten more bytes follow it.
fn laid(bytes: &[u8]) -> Laid {
	let number = |bytes: &[u8], bits: u32| {
		assert!(bits == 8 || bytes.iter().all(|byte| *byte < 0x80));
		bytes
			.iter()
			.fold(0, |n, byte| n << bits | usize::from(*byte))
	};
	assert_eq!((&bytes[..3], bytes[5] & 0xc0), (&b"ID3"[..], 0));
	let version = bytes[3];
	let stop = 10 + number(&bytes[6..10], 7);
	let footer = version == 4 && bytes[5] & 0x10 != 0;
	// A v2.2 frame's header is a three character ID and a three byte size.
	let (name, head) = if version == 2 { (3, 6) } else { (4, 10) };
	let (mut at, mut frames) = (10, Vec::new());
	while at + head <= stop && bytes[at] != 0 {
		let size = &bytes[at + name..at + 2 * name];
		let size = number(size, if version == 4 { 7 } else { 8 });
		let id = String::from_utf8(bytes[at..at + name].to_vec()).unwrap();
		let (header, body) = bytes[at + name..at + head + size].split_at(head - name);
		frames.push((id, header.to_vec(), body.to_vec()));
		at += head + size;
	}
	Laid {
		version,
		end: stop + if footer { 10 } else { 0 },
		frames,
		padding: bytes[at..stop].to_vec(),
	}
}

// The version of the tag at the start of `bytes`, where the tag ends, and
// each frame's ID and body.
fn frames(bytes: &[u8]) -> (u8, usize, Vec<(String, Vec<u8>)>) {
	let tag = laid(bytes);
	// ID3v2.4.0-structure §3.3, Padding. The bytes after the last frame are
	// $00.
	assert!(tag.padding.iter().all(|byte| *byte == 0));
	let frames = tag.frames.into_iter().map(|(id, _, body)| (id, body));
	(tag.version, tag.end, frames.collect())
}

// ID3v2.4.0-structure §4, ID3v2 frame overview. The strings of a frame's
// body from its encoding byte on. $00 is ISO-8859-1, $01 is UTF-16 with a
// byte order mark in front of each string, and $03 is UTF-8. $00 ends a
// string.
fn strings(body: &[u8]) -> Vec<String> {
	let text = &body[1..];
	let whole = match body[0] {
		0 => text.iter().map(|byte| char::from(*byte)).collect(),
		1 => {
			let unit = match text[..2] {
				[0xff, 0xfe] => u16::from_le_bytes,
				_ => u16::from_be_bytes,
			};
			let units: Vec<u16> = text
				.chunks(2)
				.map(|pair| unit([pair[0], pair[1]]))
				.collect();
			String::from_utf16(&units).unwrap().replace('\u{feff}', "")
		}
		3 => String::from_utf8(text.to_vec()).unwrap(),
		other => panic!("encoding {other}"),
	};
	whole.split('\0').map(String::from).collect()
}

// The text of each frame named `id`.
fn held(frames: &[(String, Vec<u8>)], id: &str) -> Vec<String> {
	let named = frames.iter().filter(|(name, _)| name == id);
	named.map(|(_, body)| strings(body)[0].clone()).collect()
}

fn edits(list: &[(Field, &str)]) -> Vec<(Field, String)> {
	list.iter()
		.map(|(field, text)| (*field, text.to_string()))
		.collect()
}

// The copy a save makes beside `file`: `.vibez-`, sixteen hex digits, and
// `.tmp`. The digits are the 64 bit FNV-1a hash of the file's name. RFC 9923
// (The FNV Non-Cryptographic Hash Algorithm) §2, FNV Basics: the hash starts
// as the offset basis, and for each byte the byte is XORed into it and the
// result is multiplied by the prime. §5, FNV Constants, has both numbers.
fn copy_of(file: &Path) -> PathBuf {
	let name = file.file_name().unwrap().to_str().unwrap();
	let mut hash: u64 = 0xcbf29ce484222325;
	for byte in name.bytes() {
		hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
	}
	file.with_file_name(format!(".vibez-{hash:016x}.tmp"))
}

// No copy of a save is left in `dir`.
fn clean(dir: &Path) -> bool {
	let copy = |file: &Path| {
		let name = file.file_name().unwrap().to_string_lossy();
		name.starts_with(".vibez-") && name.ends_with(".tmp")
	};
	tree(dir).iter().all(|(file, _)| !copy(file))
}

#[test]
fn tag_save() {
	let dir = tmp("tag_save");
	let audio = fs::read(common::FIXTURE).unwrap();
	// The frames of `before` that no edit named are in `after` with the
	// flags and the bodies they had.
	let kept = |before: &[u8], after: &[u8], edited: &[&[u8]]| {
		let after = laid(after).frames;
		for frame in laid(before).frames {
			let named = edited.contains(&frame.0.as_bytes()) || edited.contains(&&frame.2[..]);
			assert!(named || after.contains(&frame), "{}", frame.0);
		}
	};

	// ID3v2.2.0 §A.2, ID3v1 Implementation, has the layout of an ID3v1 tag.
	// It is the last 128 bytes: "TAG", a title, an artist, and an album of
	// 30 bytes each, a year of 4, a comment of 30, and a genre byte. No ID3
	// document names a byte for no genre, and vibez takes $FF for it.
	let field = |text: &str, size: usize| [text.as_bytes(), &vec![0; size - text.len()]].concat();
	let old = [
		b"TAG",
		&field("old title", 30)[..],
		&field("old artist", 30),
		&field("old album", 30),
		b"1990",
		&field("old comment", 30),
		&[0xff],
	]
	.concat();
	assert_eq!(old.len(), 128);

	// A v2.3 tag stays v2.3. One value is outside ASCII, and one field is
	// cleared.
	let file = mp3(dir.join("v3.mp3"), &id3(3, 0, &rich(3)), &old);
	let before = fs::read(&file).unwrap();
	let link = dir.join("v3.link");
	fs::hard_link(&file, &link).unwrap();
	let typed = [
		(Field::Title, "título"),
		(Field::Artist, "new artist"),
		(Field::Album, ""),
		(Field::Track, "4/12"),
		(Field::Date, "2001"),
	];
	tags::save(&file, &edits(&typed)).unwrap();
	let after = fs::read(&file).unwrap();
	let (version, end, saved) = frames(&after);
	assert_eq!(version, 3);
	assert_eq!(held(&saved, "TIT2"), ["título"]);
	assert_eq!(held(&saved, "TPE1"), ["new artist"]);
	assert_eq!(held(&saved, "TALB"), [""; 0]);
	assert_eq!(held(&saved, "TRCK"), ["4/12"]);
	// ID3v2.3 §4.2.1, Text information frames - details. A v2.3 tag has its
	// year in `TYER`.
	assert_eq!(
		(held(&saved, "TYER"), held(&saved, "TDRC")),
		(vec!["2001".to_string()], vec![])
	);
	kept(
		&before,
		&after,
		&[b"TIT2", b"TPE1", b"TALB", b"TRCK", b"TYER"],
	);
	// The audio follows the tag as it was, and the ID3v1 tag holds the new
	// title in ISO-8859-1, where $ED is the i with an acute.
	let (sound, tail) = after[end..].split_at(audio.len());
	assert!(sound == audio);
	assert_eq!((tail.len(), &tail[..3]), (128, &b"TAG"[..]));
	assert_eq!(tail[3..9], b"t\xedtulo"[..]);
	assert!(tail[9..33].iter().all(|byte| *byte == 0));
	// ID3v2.2.0 §A.4, Track addition - ID3v1.1, has the comment's last byte
	// as a track when a $00 is in front of it. Each other edit is in its own
	// bytes too: the artist, the cleared album, the year, and that track. The
	// comment and the genre byte are as they were.
	assert_eq!(tail[33..43], b"new artist"[..]);
	assert!(tail[43..93].iter().all(|byte| *byte == 0));
	assert_eq!((&tail[93..97], tail[126]), (&b"2001"[..], 4));
	assert!(tail[97..126] == old[97..126] && tail[127] == old[127]);
	// The save put a new file in place and did not write into the old one,
	// so the other name of the old one still holds the old bytes.
	assert!(fs::read(&link).unwrap() == before);
	assert!(clean(&dir));
	let read = Tags::read(&file);
	assert_eq!(
		(&read.field(Field::Title).text[..], &read.locked),
		("título", &None)
	);

	// An edit changes its own field of an ID3v1 tag and no other byte. This
	// tag's comment fills its 30 bytes, so it has no byte for a track. Its
	// year is not four digits, its genre byte is past the list of names, and
	// bytes follow the $00 that ends its artist.
	let odd = [
		b"TAG",
		&field("old title", 30)[..],
		&field("old artist\0junk", 30),
		&field("old album", 30),
		b"99  ",
		b"a comment of thirty bytes long",
		&[0xc8],
	]
	.concat();
	assert_eq!(odd.len(), 128);
	let v1 = |name: &str, old: &[u8], typed: &[(Field, &str)]| {
		let file = mp3(dir.join(name), &id3(3, 0, &rich(3)), old);
		tags::save(&file, &edits(typed)).unwrap();
		let after = fs::read(&file).unwrap();
		assert!(clean(&dir));
		(after[after.len() - 128..].to_vec(), frames(&after).2)
	};
	let typed = [(Field::Title, "new title"), (Field::Track, "7")];
	let (tail, saved) = v1("odd.mp3", &odd, &typed);
	assert_eq!(tail[..33], [b"TAG", &field("new title", 30)[..]].concat());
	assert!(tail[33..] == odd[33..]);
	assert_eq!(held(&saved, "TRCK"), ["7"]);
	// A new comment makes room, and the track lands behind it whichever of
	// the two the save names first.
	let typed = [(Field::Track, "7"), (Field::Comment, "short")];
	let (tail, _) = v1("room.mp3", &odd, &typed);
	assert!(tail[..97] == odd[..97] && tail[127] == odd[127]);
	assert_eq!(tail[97..127], [&field("short", 29)[..], &[7]].concat());

	// With a $00 and a track behind it, the comment is 28 bytes. A longer
	// one is cut to them, and a character ISO-8859-1 lacks becomes `?`. A
	// date leaves its year. ID3v2.3 Appendix A, Genre List from ID3v1, has
	// Polka as genre 75.
	let tracked = [&odd[..93], b"1990", &field("old comment", 28), &[0, 5, 17]].concat();
	assert_eq!(tracked.len(), 128);
	let typed = [
		(Field::Comment, "\u{3c0} is a comment longer than its field"),
		(Field::Date, "2001-02-03"),
		(Field::Genre, "Polka"),
	];
	let (tail, _) = v1("tracked.mp3", &tracked, &typed);
	assert!(tail[..93] == tracked[..93]);
	assert_eq!(tail[93..125], b"2001? is a comment longer than i"[..]);
	assert_eq!(tail[125..], [0, 5, 75]);
	let (tail, _) = v1("track.mp3", &tracked, &[(Field::Track, "9/12")]);
	assert!(tail[..126] == tracked[..126] && tail[126..] == [9, 17]);

	// A v2.4 tag stays v2.4. An edit of the comment changes the first
	// comment with no description and leaves the German one.
	let file = mp3(dir.join("v4.mp3"), &id3(4, 0, &rich(4)), b"");
	let before = fs::read(&file).unwrap();
	let typed = [
		(Field::Comment, "new comment"),
		(Field::Genre, "dungeon synth"),
		(Field::Composer, ""),
		(Field::Disc, "2"),
		(Field::Date, "2001-02-03"),
	];
	tags::save(&file, &edits(&typed)).unwrap();
	let after = fs::read(&file).unwrap();
	let (version, end, saved) = frames(&after);
	assert_eq!(version, 4);
	// ID3v2.4.0-frames §4.10, Comments. After the encoding byte come the
	// language, the description, and the text.
	let comments = saved.iter().filter(|(id, _)| id == "COMM");
	let told = |body: &[u8]| strings(&[&body[..1], &body[4..]].concat());
	let mut comments: Vec<_> = comments
		.map(|(_, body)| (&body[1..4], told(body)))
		.collect();
	comments.sort();
	assert_eq!(
		comments,
		[
			(&b"deu"[..], vec!["".to_string(), "zweiter".to_string()]),
			(b"eng", vec!["".to_string(), "new comment".to_string()]),
			(b"eng", vec!["liner".to_string(), "described".to_string()]),
		]
	);
	assert_eq!(held(&saved, "TCON"), ["dungeon synth"]);
	assert_eq!(held(&saved, "TCOM"), [""; 0]);
	assert_eq!(held(&saved, "TPOS"), ["2"]);
	assert_eq!(held(&saved, "TDRC"), ["2001-02-03"]);
	// The first comment is the one frame of its ID that an edit named, so
	// it goes by its body and not by its ID.
	let first = comment(4, "eng", "", "a comment");
	kept(
		&before,
		&after,
		&[b"TCON", b"TCOM", b"TPOS", b"TDRC", &first[10..]],
	);
	// A file that had no ID3v1 tag has none.
	assert!(after[end..] == audio);
	assert!(clean(&dir));

	// A v2.2 tag stays v2.2, and its frames keep the names ID3v2.2.0 §4.2.1
	// and §4.15 give them.
	let old = [
		text(2, "TT2", "a title"),
		text(2, "TP1", "an artist"),
		picture(2, PICTURE),
	]
	.concat();
	let file = mp3(dir.join("old.mp3"), &id3(2, 0, &old), b"");
	tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
	let after = fs::read(&file).unwrap();
	let (version, end, saved) = frames(&after);
	assert_eq!(version, 2);
	assert_eq!(
		(held(&saved, "TT2"), held(&saved, "TP1")),
		(vec!["new title".to_string()], vec!["an artist".to_string()])
	);
	let apic = saved.iter().find(|(id, _)| id == "PIC").unwrap();
	assert!(apic.1.ends_with(PICTURE));
	assert!(after[end..] == audio);

	// A file with no tag gains a v2.4 tag.
	let file = mp3(dir.join("bare.mp3"), b"", b"");
	tags::save(&file, &edits(&[(Field::Title, "first")])).unwrap();
	let after = fs::read(&file).unwrap();
	let (version, end, saved) = frames(&after);
	assert_eq!((version, saved.len()), (4, 1));
	assert_eq!(held(&saved, "TIT2"), ["first"]);
	assert!(after[end..] == audio);
	assert!(clean(&dir));

	// Tags as two common programs write them can be edited, and a save
	// keeps what they hold. ffmpeg ends each text with $00, the text of its
	// comment too. LAME writes its comment as UTF-16 and puts no byte order
	// mark in front of the empty description. The first tag's URL ends with
	// $00 as well. A save copies each of those frames with the bytes it
	// has.
	let wide: Vec<u8> = "a comment"
		.encode_utf16()
		.flat_map(u16::to_le_bytes)
		.collect();
	let ffmpeg = [
		frame(3, "TIT2", b"\0a title\0"),
		frame(3, "TPE1", b"\0an artist\0"),
		frame(3, "COMM", b"\0und\0a comment\0"),
		frame(3, "WOAR", b"http://example.com/a\0"),
	];
	let lame = [
		text(3, "TIT2", "a title"),
		text(3, "TPE1", "an artist"),
		frame(3, "COMM", &[b"\x01eng\0\0\xff\xfe", &wide[..]].concat()),
		frame(3, "WOAR", b"http://example.com/a"),
	];
	for (name, tag) in [("ffmpeg.mp3", ffmpeg), ("lame.mp3", lame)] {
		let file = mp3(dir.join(name), &id3(3, 0, &tag.concat()), b"");
		assert_eq!(Tags::read(&file).locked, None, "{name}");
		tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
		let after = fs::read(&file).unwrap();
		let (_, end, saved) = frames(&after);
		assert_eq!(held(&saved, "TIT2"), ["new title"], "{name}");
		assert_eq!(held(&saved, "TPE1"), ["an artist"], "{name}");
		let comm = &saved.iter().find(|(id, _)| id == "COMM").unwrap().1;
		assert_eq!(comm[..], tag[2][10..], "{name}");
		let woar = &saved.iter().find(|(id, _)| id == "WOAR").unwrap().1;
		assert_eq!(woar[..], tag[3][10..], "{name}");
		assert!(after[end..] == audio);
	}
	assert!(clean(&dir));
}

#[test]
fn tag_refuse() {
	let dir = tmp("tag_refuse");
	let refuse = |file: &Path, typed: &[(Field, &str)], reason: &str| {
		let before = tree(&dir);
		let err = tags::save(file, &edits(typed)).unwrap_err();
		assert_eq!(format!("{err:#}"), reason);
		assert!(tree(&dir) == before, "{reason}");
		assert!(clean(&dir));
	};

	// A v2.3 save writes the year alone, so a year and a month don't read
	// back from the copy as typed. The writer reports no error for it.
	let file = mp3(dir.join("v3.mp3"), &id3(3, 0, &rich(3)), b"");
	let reason = tags::FIELD_NOT_SAVED.replace("<label>", "date");
	refuse(
		&file,
		&[(Field::Title, "new title"), (Field::Date, "2005-06")],
		&format!("v3.mp3: {reason}"),
	);

	// A typed value that its field can't hold is refused with the field's
	// label in front.
	let number = |label: &str| format!("{label}: {}", tags::NUMBER);
	let date = format!("date: {}", tags::DATE);
	for typed in ["x", "3/", "/12", "3/12/1", "-3"] {
		refuse(
			&file,
			&[(Field::Title, "new title"), (Field::Track, typed)],
			&number("track"),
		);
	}
	refuse(&file, &[(Field::Disc, "one")], &number("disc"));
	// ID3v2.4.0-structure §4, ID3v2 frame overview, lists the forms of a
	// timestamp. Each of these is outside them.
	for typed in [
		"june 1999",
		"99",
		"1999-6",
		"1999/06",
		"1999-13",
		"1999-06-25T",
		"1999-06-25 12:00",
	] {
		refuse(&file, &[(Field::Date, typed)], &date);
	}
	assert!(Field::Date.check("1999-06-25T12:34:56").is_ok() && Field::Track.check("").is_ok());
	// A field that holds several values takes no edit.
	let many = mp3(
		dir.join("many.mp3"),
		&id3(3, 0, &text(3, "TPE1", "one\0two")),
		b"",
	);
	refuse(
		&many,
		&[(Field::Artist, "three")],
		&format!("artist: {}", tags::SEVERAL),
	);

	// A file that reads as read-only is refused with its reason after its
	// name, and one path of these has no file.
	for (file, reason) in refused(&dir) {
		let name = file.file_name().unwrap().to_string_lossy().into_owned();
		refuse(
			&file,
			&[(Field::Title, "new title")],
			&format!("{name}: {reason}"),
		);
	}

	// ID3v2.3 §4.2.1, Text information frames - details. This tag has a year
	// and a time and no day. A date with a day and a time lands on it,
	// because the save writes the three frames of a date together.
	let time = [
		text(3, "TIT2", "a title"),
		text(3, "TYER", "1999"),
		text(3, "TIME", "1234"),
	];
	let time = mp3(dir.join("time.mp3"), &id3(3, 0, &time.concat()), b"");
	assert_eq!(Tags::read(&time).locked, None);
	tags::save(&time, &edits(&[(Field::Date, "2001-02-03T10:20")])).unwrap();
	assert_eq!(
		Tags::read(&time).field(Field::Date).text,
		"2001-02-03T10:20"
	);

	let title = |file: &Path| held(&frames(&fs::read(file).unwrap()).2, "TIT2");
	// A copy left by an earlier run is in no save's way.
	fs::write(copy_of(&file), "left over").unwrap();
	tags::save(&file, &edits(&[(Field::Title, "over a stray")])).unwrap();
	assert_eq!(title(&file), ["over a stray"]);
	assert!(clean(&dir));
	// A folder of the copy's name is in the save's way, and the save can't
	// remove it. The error says that it is still there.
	let stray = copy_of(&file);
	fs::create_dir(&stray).unwrap();
	fs::write(stray.join("keep"), "kept").unwrap();
	let before = tree(&dir);
	let err = tags::save(&file, &edits(&[(Field::Title, "in the way")])).unwrap_err();
	let left = stray.file_name().unwrap().to_string_lossy();
	let left = tags::COPY_LEFT.replace("<name>", &left);
	assert!(format!("{err:#}").contains(&left), "{err:#}");
	assert!(tree(&dir) == before);
	fs::remove_dir_all(&stray).unwrap();

	// A save through a link changes the file the link names, and the link
	// is still a link.
	#[cfg(unix)]
	{
		let link = dir.join("link.mp3");
		std::os::unix::fs::symlink(&file, &link).unwrap();
		tags::save(&link, &edits(&[(Field::Title, "through a link")])).unwrap();
		assert!(
			fs::symlink_metadata(&link)
				.unwrap()
				.file_type()
				.is_symlink()
		);
		assert_eq!(title(&file), ["through a link"]);
		assert!(clean(&dir));

		// The file that replaces the old one has its permission bits.
		use std::os::unix::fs::PermissionsExt;
		fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
		tags::save(&file, &edits(&[(Field::Title, "same bits")])).unwrap();
		let mode = fs::metadata(&file).unwrap().permissions().mode();
		assert_eq!(
			(mode & 0o777, title(&file)),
			(0o640, vec!["same bits".into()])
		);

		// The copy of a file its owner can't write could not be written
		// either, so the save is refused before it makes one.
		let shut = mp3(dir.join("shut.mp3"), &id3(3, 0, &rich(3)), b"");
		fs::set_permissions(&shut, fs::Permissions::from_mode(0o444)).unwrap();
		refuse(
			&shut,
			&[(Field::Title, "shut")],
			&format!("shut.mp3: {}", tags::FILE_LOCKED),
		);
	}

	// This clause is macOS only. `chflags uchg` sets the lock that Finder's
	// Locked box sets, and the other systems lack the command. The copy of a
	// locked file would be locked too, and nothing could remove it, so the
	// save is refused before it makes one. The lock comes off before the
	// checks, so that a failure leaves a folder the next run can clear.
	#[cfg(target_os = "macos")]
	{
		let locked = mp3(dir.join("locked.mp3"), &id3(3, 0, &rich(3)), b"");
		let flag = |flag: &str, file: &Path| {
			let mut run = std::process::Command::new("chflags");
			run.arg(flag).arg(file).status().unwrap().success()
		};
		assert!(flag("uchg", &locked));
		let before = tree(&dir);
		let saved = tags::save(&locked, &edits(&[(Field::Title, "locked")]));
		let copy = copy_of(&locked);
		flag("nouchg", &locked);
		let _ = copy.exists() && flag("nouchg", &copy);
		assert_eq!(
			format!("{:#}", saved.unwrap_err()),
			format!("locked.mp3: {}", tags::FILE_LOCKED)
		);
		assert!(tree(&dir) == before);
		assert!(clean(&dir));

		// A save keeps the file's extended attributes, which hold Finder's
		// tags among other things. `xattr` is the system's command for them.
		let attr = |args: &[&str]| {
			let mut run = std::process::Command::new("xattr");
			run.args(args).arg(&locked).output().unwrap()
		};
		assert!(attr(&["-w", "user.vibez.note", "kept"]).status.success());
		tags::save(&locked, &edits(&[(Field::Title, "unlocked")])).unwrap();
		let note = attr(&["-p", "user.vibez.note"]).stdout;
		assert_eq!(String::from_utf8_lossy(&note).trim_end(), "kept");
	}

	// With the file held open, a save lands in full or changes nothing. A
	// rename over an open file is refused on some systems.
	let handle = fs::File::open(&file).unwrap();
	let before = fs::read(&file).unwrap();
	match tags::save(&file, &edits(&[(Field::Title, "held open")])) {
		Ok(()) => assert_eq!(title(&file), ["held open"]),
		Err(_) => assert!(fs::read(&file).unwrap() == before),
	}
	drop(handle);
	assert!(clean(&dir));
}

#[test]
fn date_refused() {
	let date = format!("date: {}", tags::DATE);
	// ID3v2.4.0-structure §4, ID3v2 frame overview, bases a timestamp on ISO
	// 8601, whose calendar is the Gregorian one. Each of these has a
	// timestamp's form, and its year is 0000 or its month lacks its day.
	// 1900 is no leap year, and 2000 is one.
	for typed in [
		"0000",
		"0000-06-25",
		"1999-02-29",
		"1900-02-29",
		"2000-02-30",
		"1999-02-31",
		"1999-04-31",
		"1999-06-31",
		"1999-09-31",
		"1999-11-31",
		"1999-02-29T12:34",
	] {
		let err = Field::Date.check(typed).unwrap_err();
		assert_eq!(format!("{err:#}"), date, "{typed}");
	}
	for typed in [
		"0001",
		"1999-02",
		"1999-02-28",
		"1996-02-29",
		"2000-02-29",
		"2000-02-29T12:34:56",
		"1999-04-30",
		"1999-12-31",
	] {
		assert!(Field::Date.check(typed).is_ok(), "{typed}");
	}

	// A save refuses such a date before it makes a copy, and a leap day
	// reads back from the file as typed.
	let dir = tmp("date_refused");
	let file = mp3(dir.join("v4.mp3"), &id3(4, 0, &rich(4)), b"");
	let before = tree(&dir);
	let err = tags::save(&file, &edits(&[(Field::Date, "1999-02-31")])).unwrap_err();
	assert_eq!(format!("{err:#}"), date);
	assert!(tree(&dir) == before);
	tags::save(&file, &edits(&[(Field::Date, "2000-02-29")])).unwrap();
	assert_eq!(Tags::read(&file).field(Field::Date).text, "2000-02-29");
}

#[cfg(unix)]
#[test]
fn locked_at_read() {
	use std::os::unix::fs::PermissionsExt;
	let dir = tmp("locked_at_read");
	let file = mp3(dir.join("shut.mp3"), &id3(3, 0, &rich(3)), b"");
	let mode = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
	assert_eq!(Tags::read(&file).locked, None);

	// A file its owner can't write reads as read-only, and its tags still
	// show. The reason is one of the read's, and not the save's "not saved".
	mode(0o444);
	let read = Tags::read(&file);
	let why = read.locked.as_deref().unwrap();
	assert_eq!(why, tags::UNWRITABLE);
	assert!(why.starts_with("read-only, ") && why != tags::FILE_LOCKED);
	assert_eq!(read.field(Field::Title).text, "a title");
	// Each read looks at the file as it is then.
	mode(0o644);
	assert_eq!(Tags::read(&file).locked, None);

	// This clause is macOS only, as the one in `tag_refuse` is. The lock
	// comes off before the check, so that a failure leaves a folder the next
	// run can clear.
	#[cfg(target_os = "macos")]
	{
		let flag = |flag: &str| {
			let mut run = std::process::Command::new("chflags");
			run.arg(flag).arg(&file).status().unwrap().success()
		};
		assert!(flag("uchg"));
		let read = Tags::read(&file);
		flag("nouchg");
		assert_eq!(read.locked, Some(tags::UNWRITABLE.into()));
	}
}

#[test]
fn art_picture() {
	let dir = tmp("art_picture");
	// ID3v2.3 §4.15, Attached picture. The picture type is $03 for the front
	// cover, $04 for the back cover, and $00 for any other picture. A tag
	// holds one picture to a description, so each gets its own.
	let apic = |kind: u8, name: &str| {
		let body = [
			b"\0image/png\0",
			&[kind][..],
			name.as_bytes(),
			b"\0",
			name.as_bytes(),
		];
		frame(3, "APIC", &body.concat())
	};
	let cover = |file: &Path| model::picture(file).map(|bytes| String::from_utf8(bytes).unwrap());

	// The front cover is the track's picture, though another comes first.
	let frames = [apic(4, "back"), apic(3, "front"), apic(0, "other")].concat();
	let file = mp3(dir.join("front.mp3"), &id3(3, 0, &frames), b"");
	assert_eq!(cover(&file).as_deref(), Some("front"));

	// With no front cover, the first picture is.
	let frames = [apic(4, "back"), apic(0, "other")].concat();
	let file = mp3(dir.join("back.mp3"), &id3(3, 0, &frames), b"");
	assert_eq!(cover(&file).as_deref(), Some("back"));
}

// A frame of a v2.3 or a v2.4 tag with its two flag bytes set.
fn flagged(version: u8, id: &str, flags: [u8; 2], body: &[u8]) -> Vec<u8> {
	let mut frame = frame(version, id, body);
	frame[8..10].copy_from_slice(&flags);
	frame
}

// An ID3v1 tag. ID3v2.2.0 §A.2, ID3v1 Implementation: "TAG", a title, an
// artist, and an album of 30 bytes each, a year of 4, a comment of 30, and a
// genre byte. §A.4, Track addition - ID3v1.1: the comment is 28 bytes, a $00
// follows it, and the byte after that is the track.
fn old_tag(year: &str, track: u8, genre: u8) -> Vec<u8> {
	let field = |text: &str, size: usize| [text.as_bytes(), &vec![0; size - text.len()]].concat();
	let old = [
		b"TAG",
		&field("old title", 30)[..],
		&field("old artist", 30),
		&field("old album", 30),
		&field(year, 4),
		&field("old comment", 28),
		&[0, track, genre],
	]
	.concat();
	assert_eq!(old.len(), 128);
	old
}

#[test]
fn tag_copy() {
	let dir = tmp("tag_copy");
	// ID3v2.2.0 §4.3.1, URL link frames - details, has `WAR` for the
	// artist's page, and §4.2.2 has `TXX` for a user's own text.
	let old = [
		text(2, "TT2", "a title"),
		text(2, "TP1", "an artist"),
		picture(2, PICTURE),
		comment(2, "eng", "", "a comment"),
		frame(2, "WAR", b"http://example.com/a"),
		frame(2, "TXX", b"\0note\0one"),
	]
	.concat();
	// ID3v2.3 §4.18, Popularimeter. The body is an address, $00, a rating
	// byte, and a counter.
	let rated = b"a@example.com\0\xc8\0\0\0\x05";
	// ID3v2.3 §3.3.1, Frame header flags. The first byte is %abc00000, where
	// b says to discard the frame when the file's audio changes and c says
	// the frame is read only. The second is %ijk00000, where k says a group
	// byte follows the header.
	let three = [
		rich(3),
		frame(3, "POPM", rated),
		flagged(3, "TBPM", [0x20, 0], b"\x00120"),
		flagged(3, "PRIV", [0x40, 0], b"org.example\0\x01\x02"),
		flagged(3, "TXXX", [0, 0x20], b"\x07\0group\0two"),
	]
	.concat();
	// ID3v2.4.0-structure §4.1, Frame header flags. The first byte is
	// %0abc0000 with the same three flags. The second is %0h00kmnp, where h
	// says a group byte follows the header, n says the frame is
	// unsynchronised, and p says a data length indicator follows the header:
	// the size the frame would have with no flag set, as a synchsafe
	// integer. This picture is a back cover, $04.
	let back = [b"\0image/png\0\x04back\0", SYNC].concat();
	let back = [&synchsafe(back.len())[..], &unsync(&back)].concat();
	let four = [
		rich(4),
		frame(4, "POPM", rated),
		flagged(4, "TBPM", [0x10, 0], b"\x00120"),
		flagged(4, "PRIV", [0x20, 0], b"org.example\0\x01\x02"),
		flagged(4, "TXXX", [0, 0x40], b"\x07\0group\0two"),
		flagged(4, "APIC", [0, 0x03], &back),
	]
	.concat();
	for (version, tag, title) in [(2, old, "TT2"), (3, three, "TIT2"), (4, four, "TIT2")] {
		let file = mp3(
			dir.join(format!("v{version}.mp3")),
			&id3(version, 0, &tag),
			b"",
		);
		let before = laid(&fs::read(&file).unwrap()).frames;
		assert_eq!(Tags::read(&file).locked, None, "v2.{version}");
		tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
		let after = laid(&fs::read(&file).unwrap());
		assert_eq!(after.version, version);
		// Each frame but the title's has the ID, the size, the flags, and
		// the body it had, and the frames are in the order they were in.
		assert_eq!(after.frames.len(), before.len(), "v2.{version}");
		for (new, old) in after.frames.iter().zip(&before) {
			assert_eq!(new.0, old.0, "v2.{version}");
			assert!(new.0 == title || new == old, "v2.{version} {}", old.0);
		}
		let read = Tags::read(&file);
		assert_eq!(read.field(Field::Title).text, "new title");
		assert_eq!(read.field(Field::Artist).text, "an artist");
		assert!(clean(&dir));
	}
}

#[test]
fn now_editable() {
	let dir = tmp("now_editable");
	let audio = fs::read(common::FIXTURE).unwrap();
	for file in editable(&dir) {
		let name = file.file_name().unwrap().to_string_lossy().into_owned();
		let read = Tags::read(&file);
		assert_eq!(read.locked, None, "{name}");
		assert_eq!(read.field(Field::Title).text, "a title", "{name}");
		let before = fs::read(&file).unwrap();
		tags::save(&file, &edits(&[(Field::Album, "new album")])).unwrap();
		let after = fs::read(&file).unwrap();
		let read = Tags::read(&file);
		assert_eq!(read.locked, None, "{name}");
		assert_eq!(read.field(Field::Album).text, "new album", "{name}");
		assert_eq!(read.field(Field::Title).text, "a title", "{name}");
		assert!(clean(&dir));
		let saved = laid(&after);
		assert!(after[saved.end..].ends_with(&audio), "{name}");
		// The test's walker reads a tag in the form a save writes, and
		// three of these tags were in another form.
		if ["unsync4.mp3", "zeros.mp3", "extended.mp3"].contains(&&name[..]) {
			continue;
		}
		// Each frame but the album's is as it was.
		let others = |frames: Vec<(String, Vec<u8>, Vec<u8>)>| {
			let other = frames
				.into_iter()
				.filter(|frame| !frame.0.starts_with("TAL"));
			other.collect::<Vec<_>>()
		};
		assert!(
			others(saved.frames) == others(laid(&before).frames),
			"{name}"
		);
	}

	// ID3v2.4.0-structure §4.1.2, Frame format flags. The tag said each of
	// its frames was unsynchronised. The saved tag doesn't say so, so the
	// picture's own flag, %00000010, does. Its body is as it was, and the
	// picture is read from it.
	let after = fs::read(dir.join("unsync4.mp3")).unwrap();
	let saved = laid(&after).frames;
	let apic = saved.iter().find(|frame| frame.0 == "APIC").unwrap();
	let body = [b"\0image/png\0\x03\0", SYNC].concat();
	assert_eq!((apic.1[5], &apic.2), (0x02, &unsync(&body)));
	assert_eq!(
		model::picture(&dir.join("unsync4.mp3")),
		Some(SYNC.to_vec())
	);

	// The $00 bytes that led the tag follow it now, and the audio follows
	// them.
	let after = fs::read(dir.join("zeros.mp3")).unwrap();
	let saved = laid(&after);
	assert_eq!(held(&frames(&after).2, "TIT2"), ["a title"]);
	assert!(after[saved.end..] == [&[0; 16][..], &audio].concat());

	// The saved tag has no extended header, and it holds the frame that
	// followed the one it had.
	let after = fs::read(dir.join("extended.mp3")).unwrap();
	let saved = frames(&after).2;
	assert_eq!(saved.len(), 2);
	assert_eq!(
		(held(&saved, "TIT2"), held(&saved, "TALB")),
		(vec!["a title".to_string()], vec!["new album".to_string()])
	);

	// No tag, and inside the audio the ten bytes of a v2.3 header that gives
	// a tag 32 bytes. A header there starts no tag, so the file reads as one
	// that has none. A save puts a v2.4 tag in front of the file, and every
	// byte the file had follows it, the header among them.
	let mut inside = audio.clone();
	inside[600..610].copy_from_slice(b"ID3\x03\0\0\0\0\0\x20");
	let file = dir.join("inside.mp3");
	fs::write(&file, &inside).unwrap();
	let read = Tags::read(&file);
	assert_eq!((read.locked.as_deref(), &read.format[..]), (None, "mp3"));
	assert_eq!(read.fields, <[tags::Value; 10]>::default());
	tags::save(&file, &edits(&[(Field::Album, "new album")])).unwrap();
	let after = fs::read(&file).unwrap();
	let read = Tags::read(&file);
	assert_eq!(
		(read.locked.as_deref(), &read.format[..]),
		(None, "mp3, ID3v2.4")
	);
	assert_eq!(read.field(Field::Album).text, "new album");
	assert!(clean(&dir));
	let saved = laid(&after);
	assert_eq!(saved.version, 4);
	assert!(after[saved.end..] == inside);
}

#[test]
fn tag_version() {
	let dir = tmp("tag_version");
	let audio = fs::read(common::FIXTURE).unwrap();
	// ID3v2.2.0 §4.2.1, Text information frames - details. `TYE` is a year,
	// `TDA` a day and a month as DDMM, `TIM` an hour and a minute as HHMM,
	// and `TRD` the recording dates as free text.
	let dated = [
		text(2, "TT2", "a title"),
		text(2, "TYE", "1999"),
		text(2, "TDA", "2506"),
		text(2, "TIM", "1234"),
		text(2, "TRD", "4th-7th June, 12th June"),
	]
	.concat();
	let file = mp3(dir.join("v2.mp3"), &id3(2, 0, &dated), b"");
	let before = laid(&fs::read(&file).unwrap()).frames;
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Artist, "new artist")])).unwrap();
	let after = fs::read(&file).unwrap();
	let saved = laid(&after);
	assert_eq!(saved.version, 2);
	// The four date frames and the title are as they were, and the artist
	// is in the name ID3v2.2.0 §4.2.1 gives it.
	assert!(saved.frames[1..] == before[..]);
	assert_eq!(held(&frames(&after).2, "TP1"), ["new artist"]);
	assert!(after[saved.end..] == audio);
	let read = Tags::read(&file);
	assert_eq!(read.format, "mp3, ID3v2.2");
	assert_eq!(read.field(Field::Date).text, "1999-06-25T12:34");

	for version in [3, 4] {
		let file = mp3(
			dir.join(format!("v{version}.mp3")),
			&id3(version, 0, &rich(version)),
			b"",
		);
		tags::save(&file, &edits(&[(Field::Artist, "new artist")])).unwrap();
		let (saved, _, held) = frames(&fs::read(&file).unwrap());
		assert_eq!(saved, version);
		assert!(held.iter().any(|(id, _)| id == "TPE1"));
		assert_eq!(Tags::read(&file).format, format!("mp3, ID3v2.{version}"));
	}

	// A file with no ID3v2 tag gains a v2.4 one.
	let file = mp3(dir.join("bare.mp3"), b"", b"");
	tags::save(&file, &edits(&[(Field::Artist, "new artist")])).unwrap();
	let (saved, _, held) = frames(&fs::read(&file).unwrap());
	assert_eq!((saved, held.len()), (4, 1));
	assert_eq!(Tags::read(&file).format, "mp3, ID3v2.4");
	assert!(clean(&dir));
}

#[test]
fn tag_shape() {
	let dir = tmp("tag_shape");
	let audio = fs::read(common::FIXTURE).unwrap();
	let old = old_tag("1990", 5, 17);

	// ID3v2.3 §3.1, ID3v2 header. Flag bit 7 says the tag is
	// unsynchronised, and bit 6 that an extended header follows. §3.2,
	// ID3v2 extended header: its size, which is 6, two flag bytes, and the
	// size of the padding. This tag has 300 bytes of padding.
	let held = [
		text(3, "TIT2", "a title"),
		text(3, "TPE1", "an artist"),
		picture(3, SYNC),
	]
	.concat();
	let extended = [0, 0, 0, 6, 0, 0, 0, 0, 1, 44];
	let tag = [&extended[..], &held, &[0; 300]].concat();
	let file = mp3(dir.join("v3.mp3"), &id3(3, 0xc0, &unsync(&tag)), &old);
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
	let after = fs::read(&file).unwrap();
	// `laid` checks that the tag starts the file, that its size is a
	// synchsafe integer, and that neither flag is set.
	let saved = laid(&after);
	assert_eq!((saved.version, after[5]), (3, 0));
	// The padding has the length it had, and each byte of it is $00.
	assert_eq!(saved.padding, [0; 300]);
	let ids: Vec<_> = saved.frames.iter().map(|frame| &frame.0[..]).collect();
	assert_eq!(ids, ["TIT2", "TPE1", "APIC"]);
	// The picture's body is the one the tag held under its
	// unsynchronisation.
	assert!(saved.frames[2].2.ends_with(SYNC));
	// The audio and the ID3v1 tag follow, and of that tag only the title's
	// bytes differ.
	let (sound, tail) = after[saved.end..].split_at(audio.len());
	assert!(sound == audio);
	assert_eq!(tail.len(), 128);
	assert_eq!(tail[3..12], b"new title"[..]);
	assert!(tail[..3] == old[..3] && tail[12..] == old[12..]);

	// ID3v2.4.0-structure §3.4, ID3v2 footer. Flag bit 4 says a footer
	// follows the frames: "3DI" and then the header's last seven bytes. A
	// tag with a footer has no padding. The private frame's size, 300, is
	// $00 00 02 2C as a synchsafe integer.
	let private = [&b"o\0"[..], &[0xaa; 298]].concat();
	let held = [
		text(4, "TIT2", "a title"),
		frame(4, "PRIV", &private),
		text(4, "TPE1", "an artist"),
	]
	.concat();
	let head = id3(4, 0x10, &held);
	let tag = [&head[..], b"3DI", &head[3..10]].concat();
	let file = mp3(dir.join("footer.mp3"), &tag, b"");
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Title, "a longer title")])).unwrap();
	let after = fs::read(&file).unwrap();
	// `laid` checks that each frame's size is a synchsafe integer.
	let saved = laid(&after);
	assert_eq!((saved.version, after[5], saved.padding.len()), (4, 0x10, 0));
	assert_eq!(saved.frames[1].1[..4], [0, 0, 2, 44]);
	assert!(saved.frames[1].2 == private);
	let footer = &after[saved.end - 10..saved.end];
	assert_eq!((&footer[..3], &footer[3..]), (&b"3DI"[..], &after[3..10]));
	assert!(after[saved.end..] == audio);
	let read = Tags::read(&file);
	assert_eq!(read.field(Field::Title).text, "a longer title");
	assert_eq!(read.field(Field::Artist).text, "an artist");

	// ID3v2.4.0-structure §3.3, Padding: a tag "MUST NOT have any padding
	// when a tag footer is added to the tag". This one has a footer and 20
	// bytes of padding, and the saved tag has the footer and none.
	let held = [text(4, "TIT2", "a title"), vec![0; 20]].concat();
	let head = id3(4, 0x10, &held);
	let tag = [&head[..], b"3DI", &head[3..10]].concat();
	let file = mp3(dir.join("padded.mp3"), &tag, b"");
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
	let after = fs::read(&file).unwrap();
	let saved = laid(&after);
	assert_eq!((after[5], saved.padding.len()), (0x10, 0));
	let footer = &after[saved.end - 10..saved.end];
	assert_eq!((&footer[..3], &footer[3..]), (&b"3DI"[..], &after[3..10]));
	assert!(after[saved.end..] == audio);
	assert_eq!(Tags::read(&file).field(Field::Title).text, "new title");

	// A new tag has 1024 bytes of padding.
	let file = mp3(dir.join("bare.mp3"), b"", b"");
	tags::save(&file, &edits(&[(Field::Title, "first")])).unwrap();
	let after = fs::read(&file).unwrap();
	let saved = laid(&after);
	assert_eq!((saved.version, after[5]), (4, 0));
	assert_eq!(saved.padding, [0; 1024]);
	assert!(after[saved.end..] == audio);
	assert!(clean(&dir));
}

#[test]
fn sloppy() {
	let dir = tmp("sloppy");
	let audio = fs::read(common::FIXTURE).unwrap();
	let pair = |v: u8| [text(v, "TIT2", "a title"), text(v, "TPE1", "an artist")].concat();
	// A save of a new title, and what the file holds after it. Each other
	// frame has the body it had, and the fields read from the saved file.
	let save = |name: &str, tag: &[u8], lead: &[u8], bodies: &[(&str, &[u8])]| {
		let file = mp3(dir.join(name), &[lead, tag].concat(), b"");
		let read = Tags::read(&file);
		assert_eq!(read.locked, None, "{name}");
		assert_eq!(read.field(Field::Title).text, "a title", "{name}");
		assert_eq!(read.field(Field::Artist).text, "an artist", "{name}");
		tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
		let after = fs::read(&file).unwrap();
		let saved = laid(&after);
		assert_eq!(held(&frames(&after).2, "TIT2"), ["new title"], "{name}");
		for (id, body) in bodies {
			let frame = saved.frames.iter().find(|frame| frame.0 == *id);
			assert!(frame.is_some_and(|frame| frame.2 == *body), "{name} {id}");
		}
		assert_eq!(saved.frames.len(), bodies.len() + 1, "{name}");
		// The tag starts the file, and the bytes that led it follow it.
		assert!(after[saved.end..] == [lead, &audio].concat(), "{name}");
		let read = Tags::read(&file);
		assert_eq!(read.locked, None, "{name}");
		assert_eq!(read.field(Field::Title).text, "new title", "{name}");
		assert_eq!(read.field(Field::Artist).text, "an artist", "{name}");
		assert!(clean(&dir));
		saved
	};
	let artist = &text(3, "TPE1", "an artist")[10..];
	// A tag the model can't walk without a guess. The file is read-only, a
	// save is refused, and no byte of the file changes.
	let refuse = |name: &str, tag: &[u8]| {
		let file = mp3(dir.join(name), tag, b"");
		let before = fs::read(&file).unwrap();
		let locked = Tags::read(&file).locked;
		assert_eq!(locked.as_deref(), Some(tags::UNREADABLE), "{name}");
		let err = tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap_err();
		assert_eq!(format!("{err:#}"), format!("{name}: {}", tags::UNREADABLE));
		assert!(fs::read(&file).unwrap() == before && clean(&dir), "{name}");
	};

	// A tag behind $00 bytes.
	save(
		"late.mp3",
		&id3(3, 0, &pair(3)),
		&[0; 40],
		&[("TPE1", artist)],
	);

	// ID3v2.4.0-structure §4, ID3v2 frame overview, has a frame's size as a
	// synchsafe integer. Here each is a plain number, as some programs
	// write it. The private frame's 300 is $00 00 01 2C, which is 172 as a
	// synchsafe integer, and no frame starts 172 bytes into that body.
	let private = [&b"o\0"[..], &[0xaa; 298]].concat();
	let sized = [&b"PRIV"[..], &300u32.to_be_bytes(), &[0, 0], &private].concat();
	let tag = [
		text(4, "TIT2", "a title"),
		sized,
		text(4, "TPE1", "an artist"),
	]
	.concat();
	let saved = save(
		"plain.mp3",
		&id3(4, 0, &tag),
		b"",
		&[("PRIV", &private), ("TPE1", artist)],
	);
	// The saved size is the synchsafe integer.
	assert_eq!(saved.frames[1].1[..4], [0, 0, 2, 44]);

	// The same tag with a $00 byte 172 bytes into the private frame's body.
	// Padding starts with such a byte, so the frame may end there, with a
	// synchsafe size. Nothing in the tag says which reading is right.
	let mut ended = private.clone();
	ended[172] = 0;
	let sized = [&b"PRIV"[..], &300u32.to_be_bytes(), &[0, 0], &ended].concat();
	let tag = [
		text(4, "TIT2", "a title"),
		sized,
		text(4, "TPE1", "an artist"),
	]
	.concat();
	refuse("ended.mp3", &id3(4, 0, &tag));

	// ID3v2.4.0-frames §4.8, Unsynchronised lyrics/text transcription. The
	// body is an encoding byte, a language, a description and $00, and the
	// text. These lyrics are 300 bytes too, and the four bytes 172 into them
	// are `long`, which reads as a frame's ID. No frame starts there: its
	// size would be the four bytes ` ago`, which run past the tag.
	let words = "these are the words of a song that someone typed in long ago\n".repeat(5);
	let lyrics = [&b"\0eng\0"[..], &words.as_bytes()[7..302]].concat();
	assert_eq!((lyrics.len(), &lyrics[172..180]), (300, &b"long ago"[..]));
	let sized = [&b"USLT"[..], &300u32.to_be_bytes(), &[0, 0], &lyrics].concat();
	let tag = [
		text(4, "TIT2", "a title"),
		sized,
		text(4, "TPE1", "an artist"),
	]
	.concat();
	save(
		"lyrics.mp3",
		&id3(4, 0, &tag),
		b"",
		&[("USLT", &lyrics), ("TPE1", artist)],
	);

	// A well formed tag reads both ways as well, when $00 padding follows a
	// frame of 128 bytes or more. Read as a plain number, the private
	// frame's size is 556, and the 256 bytes past its body are padding. The
	// synchsafe reading is the document's, so it holds. The frame keeps its
	// 300 bytes, and the padding its 1024.
	let tag = [
		text(4, "TIT2", "a title"),
		text(4, "TPE1", "an artist"),
		frame(4, "PRIV", &private),
		vec![0; 1024],
	]
	.concat();
	let saved = save(
		"both.mp3",
		&id3(4, 0, &tag),
		b"",
		&[("TPE1", artist), ("PRIV", &private)],
	);
	assert_eq!(saved.padding.len(), 1024);
	// With other bytes in that padding, neither reading holds. The
	// synchsafe one leaves them behind the frames, and the plain one would
	// take them into the private frame's body.
	let stuffed = [&[0; 4][..], &b"junk".repeat(5), &[0; 1000]].concat();
	let tag = [
		text(4, "TIT2", "a title"),
		text(4, "TPE1", "an artist"),
		frame(4, "PRIV", &private),
		stuffed,
	]
	.concat();
	refuse("stuffed.mp3", &id3(4, 0, &tag));

	// One frame's size is a plain number, 200 as $00 00 00 C8, and the
	// picture's is the synchsafe integer for 300. Neither reading walks the
	// whole tag: 200 is no synchsafe integer, and the picture's size read as
	// a plain number, 556, runs past the tag.
	let cover = [&b"\0image/png\0\x03\0"[..], &[0xaa; 287]].concat();
	let short = [&b"o\0"[..], &[0xbb; 198]].concat();
	let sized = [&b"PRIV"[..], &200u32.to_be_bytes(), &[0, 0], &short].concat();
	let tag = [
		text(4, "TIT2", "a title"),
		frame(4, "APIC", &cover),
		sized,
		text(4, "TPE1", "an artist"),
		text(4, "TALB", "an album"),
	]
	.concat();
	refuse("mixed.mp3", &id3(4, 0, &tag));
	// With $00 padding behind the frames, the 556 bytes fit, and they take
	// the three frames behind the picture into its body. The private frame
	// starts where the picture's synchsafe size ends, so the plain reading
	// of that size doesn't hold either.
	refuse("room.mp3", &id3(4, 0, &[&tag[..], &[0; 16]].concat()));
	// The same frames and padding with every size a plain number, as old
	// iTunes wrote them, read one way only. The picture's 300 is 172 as a
	// synchsafe integer, and the $AA byte 172 bytes into its body starts
	// neither a frame nor padding. `frame` builds a v2.3 frame with the same
	// header and the plain number.
	let tag = [
		text(4, "TIT2", "a title"),
		frame(3, "APIC", &cover),
		frame(3, "PRIV", &short),
		text(4, "TPE1", "an artist"),
		text(4, "TALB", "an album"),
		vec![0; 16],
	]
	.concat();
	let saved = save(
		"itunes.mp3",
		&id3(4, 0, &tag),
		b"",
		&[
			("APIC", &cover),
			("PRIV", &short),
			("TPE1", artist),
			("TALB", b"\0an album"),
		],
	);
	assert_eq!(saved.padding.len(), 16);

	// ID3v2.3 §3.3, ID3v2 frame overview, makes a frame's ID of A to Z and
	// 0 to 9. These two have a lowercase letter and a hyphen.
	let odd = [
		pair(3),
		frame(3, "XSOa", b"\0sort"),
		frame(3, "X-ab", b"\x01\x02\x03"),
	]
	.concat();
	save(
		"odd.mp3",
		&id3(3, 0, &odd),
		b"",
		&[
			("TPE1", artist),
			("XSOa", b"\0sort"),
			("X-ab", b"\x01\x02\x03"),
		],
	);

	// ID3v2.3 §3.1 has the padding as $00 bytes. This padding holds other
	// bytes behind its first $00, and the saved padding is as long and is
	// all $00.
	let junk = [&[0; 4][..], &b"junk".repeat(5)].concat();
	let saved = save(
		"junk.mp3",
		&id3(3, 0, &[pair(3), junk].concat()),
		b"",
		&[("TPE1", artist)],
	);
	assert_eq!(saved.padding, [0; 24]);
	// What follows these frames starts with no $00. It reads as a frame
	// whose size runs past the tag's end, and it may be one, in a tag whose
	// size is wrong. So it is no padding.
	let past = b"JUNK\x7f\xff\xff\xff\0\0 and more";
	refuse("past.mp3", &id3(3, 0, &[&pair(3)[..], past].concat()));
	// A whole frame behind a $00 byte is no padding either. Nor is the
	// sync that starts a frame of audio, which is a $FF byte and a byte with
	// its top three bits set, as ID3v2.3 §5, The unsynchronisation scheme,
	// has it.
	let gap = [&pair(3)[..], &[0; 4], &text(3, "TALB", "an album")].concat();
	refuse("gap.mp3", &id3(3, 0, &gap));
	let sync = [&pair(3)[..], &[0; 4], &[0xff, 0xfb, 0x90, 0xc4], &[0; 8]].concat();
	refuse("sync.mp3", &id3(3, 0, &sync));

	// ID3v2.3 §3.1, ID3v2 header, has the tag's size in the header. This
	// one is 500 bytes too large, so the tag takes in the start of the
	// audio, behind its 16 bytes of padding. The audio starts with a sync.
	let sized = |size: usize, held: &[u8]| [&b"ID3\x03\0\0"[..], &synchsafe(size), held].concat();
	let held = [&pair(3)[..], &[0; 16]].concat();
	assert_eq!(audio[..2], [0xff, 0xfb]);
	refuse("large.mp3", &sized(held.len() + 500, &held));
	// At one byte too large, the tag takes in the sync's $FF alone, and
	// the byte with the three set bits is the first one behind the tag.
	refuse("one.mp3", &sized(held.len() + 1, &held));
	// And this size is 4 bytes too small, so the artist's frame runs past
	// the tag's end. At 15 bytes too small, the tag ends inside that frame's
	// header.
	refuse("small.mp3", &sized(pair(3).len() - 4, &pair(3)));
	refuse("cut.mp3", &sized(pair(3).len() - 15, &pair(3)));
}

// A file whose v2.4 tag reads two ways, with nothing to say which is right.
// It is read-only, a save of `field` is refused, and no byte of the file
// changes.
fn unsure(file: &Path, field: Field) {
	let name = file.file_name().unwrap().to_string_lossy();
	let before = fs::read(file).unwrap();
	let locked = Tags::read(file).locked;
	assert_eq!(locked.as_deref(), Some(tags::UNREADABLE), "{name}");
	let err = tags::save(file, &edits(&[(field, "new")])).unwrap_err();
	assert_eq!(format!("{err:#}"), format!("{name}: {}", tags::UNREADABLE));
	assert!(fs::read(file).unwrap() == before, "{name}");
	assert!(clean(file.parent().unwrap()), "{name}");
}

#[test]
fn odd_id() {
	let dir = tmp("odd_id");
	// ID3v2.4.0-structure §4, ID3v2 frame overview, makes a frame's ID of A
	// to Z and 0 to 9, and its size a synchsafe integer. The private frame's
	// 300 is $00 00 02 2C, which is 556 as a plain number. The frame behind
	// it has a $80 byte in its ID, so the synchsafe walk stops there. Read
	// as 556 bytes, the private frame takes that frame, the artist, and the
	// album into its body and ends in the padding.
	let private = [&b"o\0"[..], &[0xaa; 298]].concat();
	let odd = [&b"X\x80ab"[..], &synchsafe(5), &[0, 0], b"\0abcd"].concat();
	let tag = [
		text(4, "TIT2", "a title"),
		frame(4, "PRIV", &private),
		odd,
		text(4, "TPE1", "an artist"),
		text(4, "TALB", "an album"),
		vec![0; 1024],
	]
	.concat();
	unsure(
		&mp3(dir.join("odd.mp3"), &id3(4, 0, &tag), b""),
		Field::Title,
	);
}

#[test]
fn footer_padding() {
	let dir = tmp("footer_padding");
	// ID3v2.4.0-structure §3.3, Padding: a tag "MUST NOT have any padding
	// when a tag footer is added to the tag". The private frame's size is
	// $00 00 01 2C, which is 300 as a plain number and 172 as a synchsafe
	// integer, and the last 128 bytes of the 300 are $00. They are the
	// frame's own by the first reading and padding by the second. A save
	// writes a footered tag with no padding, so it would cut them out of the
	// frame. `frame` builds a v2.3 frame with the plain number.
	let private = [&b"o\0"[..], &[0xaa; 170], &[0; 128]].concat();
	let held = |title| [text(4, "TIT2", title), frame(3, "PRIV", &private)].concat();
	// ID3v2.4.0-structure §3.4, ID3v2 footer: the footer is "3DI" and then
	// the header from its version on.
	let footered = |frames: &[u8]| {
		let head = id3(4, 0x10, frames);
		[&head[..], b"3DI", &head[3..10]].concat()
	};
	let tag = footered(&held("a title"));
	unsure(&mp3(dir.join("footer.mp3"), &tag, b""), Field::Title);

	// With no footer, a save keeps the padding, so the same frames can be
	// edited. The saved tag is the old one with the new title, byte for
	// byte, so the frame has its 128 bytes by either reading.
	let file = mp3(dir.join("none.mp3"), &id3(4, 0, &held("a title")), b"");
	let before = fs::read(&file).unwrap();
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Title, "b title")])).unwrap();
	let after = fs::read(&file).unwrap();
	let tag = id3(4, 0, &held("b title"));
	assert!(after == [&tag[..], &before[tag.len()..]].concat());
	assert!(clean(&dir));

	// A footered tag that only the plain walk reads can be edited too. This
	// private frame is $AA to its end, so nothing ends it 172 bytes in, and
	// its 300 bytes are the frame's by the one reading that walks. The 20
	// $00 bytes in front of the footer are padding, and a save that drops
	// them cuts no frame. It writes the frame behind a synchsafe size.
	//
	// So can one that the plain reading can't walk. The second file's frame
	// has the synchsafe size, $00 00 02 2C, which is 556 as a plain number,
	// and 556 bytes run past the tag. The 20 $00 bytes can be no frame's end
	// there either.
	let private = [&b"o\0"[..], &[0xaa; 298]].concat();
	for (name, sizes) in [("plain.mp3", 3), ("short.mp3", 4)] {
		let old = [text(4, "TIT2", "a title"), frame(sizes, "PRIV", &private)].concat();
		let old = footered(&[&old[..], &[0; 20]].concat());
		let file = mp3(dir.join(name), &old, b"");
		let before = fs::read(&file).unwrap();
		assert_eq!(Tags::read(&file).locked, None, "{name}");
		tags::save(&file, &edits(&[(Field::Title, "b title")])).unwrap();
		let after = fs::read(&file).unwrap();
		let tag = footered(&[text(4, "TIT2", "b title"), frame(4, "PRIV", &private)].concat());
		assert!(after == [&tag[..], &before[old.len()..]].concat(), "{name}");
		assert!(clean(&dir));
	}
}

#[test]
fn own_save() {
	let dir = tmp("own_save");
	// ID3v2.4.0-structure §6.2, Synchsafe integers: seven bits to a byte, so
	// a size of 128 to 255 is $00 00 01 and one more byte, and those four
	// bytes are 128 more as a plain number. A tag with such a frame walks to
	// the same byte by both readings of its sizes when a frame ends 128
	// bytes behind that one. A tag vibez writes can have this shape. The
	// comment's frame is the large one here, and the artist's length moves
	// the ends of the frames behind it, so a few of these sixty tags have
	// it. Each tag saves, can be edited, and reads back as typed.
	//
	// A second save of each of the ten fields lands too, each on the tag as
	// the first save left it.
	let again = |file: &Path, name: &str| {
		let kept = fs::read(file).unwrap();
		for field in Field::ALL {
			fs::write(file, &kept).unwrap();
			let text = match field {
				Field::Track | Field::Disc => "7",
				Field::Date => "1999",
				_ => "another value",
			};
			let saved = tags::save(file, &edits(&[(field, text)]));
			assert!(saved.is_ok(), "{name}, {}: {saved:?}", field.label());
		}
	};
	for n in 1..=60 {
		let file = dir.join(format!("bare_{n}.mp3"));
		fs::copy(common::FIXTURE, &file).unwrap();
		let (artist, comment) = ("x".repeat(n), "c".repeat(140));
		let typed = [
			(Field::Title, "a title"),
			(Field::Album, "an album"),
			(Field::AlbumArtist, "an album artist"),
			(Field::Track, "5"),
			(Field::Disc, "1"),
			(Field::Date, "2004"),
			(Field::Genre, "Rock"),
			(Field::Composer, "a composer"),
			(Field::Artist, &artist[..]),
			(Field::Comment, &comment[..]),
		];
		let saved = tags::save(&file, &edits(&typed));
		assert!(saved.is_ok(), "{n}: {saved:?}");
		let read = Tags::read(&file);
		assert_eq!(read.locked, None, "{n}");
		for (field, text) in typed {
			assert_eq!(read.field(field).text, text, "{n}");
		}
		again(&file, &format!("bare_{n}"));
	}

	// A tag with each size a plain number, as old iTunes wrote them. The
	// comment's body is 200 bytes, $00 00 00 C8, which is no synchsafe
	// integer, so only the plain walk reads the tag. A save writes that size
	// as the synchsafe $00 00 01 48, and those bytes are 328 as a plain
	// number. The frames behind the comment are 128 bytes together, so the
	// saved tag has the shape above. `frame` builds a v2.3 frame with the
	// plain number.
	let behind = [
		text(3, "TPE1", "an artist"),
		text(3, "TALB", "an album"),
		text(3, "TDRC", "2004"),
		text(3, "TRCK", "5"),
		text(3, "TCON", "Rock"),
		text(3, "TPE2", "an album artist with a long name ok!"),
	]
	.concat();
	assert_eq!(behind.len(), 128);
	let gapless = comment(3, "eng", "iTunSMPB", &"s".repeat(187));
	assert_eq!(gapless[4..8], [0, 0, 0, 200]);
	let tag = [text(3, "TIT2", "a title"), gapless, behind, vec![0; 1024]].concat();
	let file = mp3(dir.join("itunes.mp3"), &id3(4, 0, &tag), b"");
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Title, "b title")])).unwrap();
	let read = Tags::read(&file);
	assert_eq!(read.locked, None);
	let typed = [
		(Field::Title, "b title"),
		(Field::Artist, "an artist"),
		(Field::Album, "an album"),
		(Field::AlbumArtist, "an album artist with a long name ok!"),
		(Field::Track, "5"),
		(Field::Date, "2004"),
		(Field::Genre, "Rock"),
	];
	for (field, text) in typed {
		assert_eq!(read.field(field).text, text);
	}
	again(&file, "itunes");
	assert!(clean(&dir));
}

#[test]
fn frame_flags() {
	let dir = tmp("frame_flags");
	// ID3v2.3 §3.3.1, Frame header flags, has the status flags as
	// %abc00000, and ID3v2.4.0-structure §4.1 has them as %0abc0000. Flag a
	// says to discard the frame, when it is unknown, once the tag is
	// altered. Flag c says the frame is read only.
	for (version, alter, fixed) in [(3, 0x80, 0x20), (4, 0x40, 0x10)] {
		let v = version;
		let tag = [
			text(v, "TIT2", "a title"),
			// Two frames with IDs no document gives, and one with an ID no
			// document allows. The first and the third are flagged.
			flagged(v, "XABC", [alter, 0], b"\x01\x02\x03"),
			frame(v, "XDEF", b"\x01\x02\x03"),
			flagged(v, "X-ab", [alter, 0], b"\x01\x02\x03"),
			// A frame the model knows is kept, whatever the flag.
			flagged(v, "TALB", [alter, 0], b"\0an album"),
			flagged(v, "TPE1", [fixed, 0], b"\0an artist"),
		]
		.concat();
		let file = mp3(dir.join(format!("v{v}.mp3")), &id3(v, 0, &tag), b"");
		let before = laid(&fs::read(&file).unwrap()).frames;
		let read = Tags::read(&file);
		assert_eq!(read.locked, None, "v2.{v}");
		// The flagged field is locked, and no other is.
		let locked = Field::ALL.map(|field| read.field(field).locked);
		let mut expected = [None; 10];
		expected[Field::Artist as usize] = Some(tags::FLAGGED);
		assert_eq!(locked, expected, "v2.{v}");
		assert_eq!(read.field(Field::Artist).text, "an artist");

		// A save that edits the locked field is refused, and the file is as
		// it was.
		let bytes = fs::read(&file).unwrap();
		let typed = [(Field::Title, "new title"), (Field::Artist, "new artist")];
		let err = tags::save(&file, &edits(&typed)).unwrap_err();
		assert_eq!(format!("{err:#}"), format!("artist: {}", tags::FLAGGED));
		assert!(fs::read(&file).unwrap() == bytes && clean(&dir));

		// A save of another field drops the two flagged frames that the
		// model doesn't know. It keeps each other frame byte for byte, the
		// read-only one too.
		tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
		let after = laid(&fs::read(&file).unwrap()).frames;
		let ids: Vec<_> = after.iter().map(|frame| &frame.0[..]).collect();
		assert_eq!(ids, ["TIT2", "XDEF", "TALB", "TPE1"], "v2.{v}");
		assert!(after[1] == before[2] && after[2..] == before[4..], "v2.{v}");
		let read = Tags::read(&file);
		assert_eq!(read.field(Field::Title).text, "new title");
		assert_eq!(read.field(Field::Album).text, "an album");
		assert_eq!(read.field(Field::Artist).locked, Some(tags::FLAGGED));
	}

	// ID3v2.3 §4.2.1, Text information frames - details. `TDAT` and `TIME`
	// hold the date's day and its time, so the model knows them, though the
	// reader folds them into another frame. The album's frame holds no
	// byte, and the reader skips such a frame. Each of these has flag a set,
	// and each stays through a save of the title, because a frame of one of
	// the ten fields is known whatever the reader makes of it.
	let tag = [
		text(3, "TIT2", "a title"),
		flagged(3, "TYER", [0x80, 0], b"\x001999"),
		flagged(3, "TDAT", [0x80, 0], b"\x002506"),
		flagged(3, "TIME", [0x80, 0], b"\x001234"),
		flagged(3, "TALB", [0x80, 0], b""),
	]
	.concat();
	let file = mp3(dir.join("dated.mp3"), &id3(3, 0, &tag), b"");
	let before = laid(&fs::read(&file).unwrap()).frames;
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
	let after = laid(&fs::read(&file).unwrap()).frames;
	assert!(after.len() == 5 && after[1..] == before[1..]);
	let read = Tags::read(&file);
	assert_eq!(read.field(Field::Date).text, "1999-06-25T12:34");

	// The reader stops at the first $00 of a URL frame. With a byte after
	// that $00, it reads no frame behind the URL. ID3v2.3 §4.2.1 has `TLAN`
	// for the languages of the text, a frame the reader has a form for, so
	// a save keeps this one, flag a and all, though the reader never gets
	// to it. And a typed artist lands: its fresh frame goes in front of the
	// others, where the reader finds it, and the old one goes.
	let tag = [
		text(3, "TIT2", "a title"),
		frame(3, "WOAR", b"http://example.com/a\0junk"),
		text(3, "TPE1", "an artist"),
		text(3, "TALB", "an album"),
		flagged(3, "TLAN", [0x80, 0], b"\0eng"),
	]
	.concat();
	let file = mp3(dir.join("behind.mp3"), &id3(3, 0, &tag), b"");
	let before = laid(&fs::read(&file).unwrap()).frames;
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Artist, "new artist")])).unwrap();
	let after = laid(&fs::read(&file).unwrap()).frames;
	let ids: Vec<_> = after.iter().map(|frame| &frame.0[..]).collect();
	assert_eq!(ids, ["TPE1", "TIT2", "WOAR", "TALB", "TLAN"]);
	assert!(after[1..3] == before[..2] && after[3..] == before[3..]);
	assert_eq!(Tags::read(&file).field(Field::Artist).text, "new artist");
	assert!(clean(&dir));
}

#[test]
fn v1_only() {
	let dir = tmp("v1_only");
	let audio = fs::read(common::FIXTURE).unwrap();
	let values = |tags: &Tags| Field::ALL.map(|field| tags.field(field).text.clone());

	// A file with an ID3v1 tag and no ID3v2 tag shows the title, the
	// artist, the album, the year, the track, and the genre of that tag.
	// ID3v2.3 Appendix A, Genre List from ID3v1, has Rock as genre 17.
	let old = old_tag("1990", 5, 17);
	let file = mp3(dir.join("old.mp3"), b"", &old);
	let read = Tags::read(&file);
	assert_eq!(read.locked, None);
	assert_eq!(
		values(&read),
		[
			"old title",
			"old artist",
			"old album",
			"",
			"5",
			"",
			"1990",
			"Rock",
			"",
			""
		]
	);
	assert!(read.fields.iter().all(|value| value.locked.is_none()));

	// The first save writes a v2.4 tag with those values and the edit. In
	// the ID3v1 tag, the album's bytes hold the edit and no other byte
	// differs.
	tags::save(&file, &edits(&[(Field::Album, "new album")])).unwrap();
	let after = fs::read(&file).unwrap();
	let (version, end, saved) = frames(&after);
	assert_eq!((version, saved.len()), (4, 6));
	for (id, text) in [
		("TIT2", "old title"),
		("TPE1", "old artist"),
		("TALB", "new album"),
		("TRCK", "5"),
		("TDRC", "1990"),
		("TCON", "Rock"),
	] {
		assert_eq!(held(&saved, id), [text], "{id}");
	}
	let (sound, tail) = after[end..].split_at(audio.len());
	assert!(sound == audio);
	assert_eq!(tail[63..72], b"new album"[..]);
	assert!(tail[72..93].iter().all(|byte| *byte == 0));
	assert!(tail[..63] == old[..63] && tail[93..] == old[93..]);
	let read = Tags::read(&file);
	assert_eq!(
		values(&read),
		[
			"old title",
			"old artist",
			"new album",
			"",
			"5",
			"",
			"1990",
			"Rock",
			"",
			""
		]
	);
	assert!(clean(&dir));

	// Appendix A lists 126 genres, 0 to 125. The first is Blues, Polka is
	// 75, and the last is Dance Hall. A byte past the list shows as no
	// genre.
	for (byte, name) in [
		(0, "Blues"),
		(75, "Polka"),
		(125, "Dance Hall"),
		(126, ""),
		(200, ""),
		(255, ""),
	] {
		let file = mp3(
			dir.join(format!("genre{byte}.mp3")),
			b"",
			&old_tag("1990", 5, byte),
		);
		let read = Tags::read(&file);
		assert_eq!(read.field(Field::Genre).text, name, "{byte}");
		assert_eq!(read.locked, None, "{byte}");
	}
	// A save of such a file writes no genre, and the genre byte stays.
	let file = dir.join("genre200.mp3");
	tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
	let after = fs::read(&file).unwrap();
	let saved = frames(&after).2;
	assert_eq!(held(&saved, "TCON"), [""; 0]);
	assert_eq!(held(&saved, "TIT2"), ["new title"]);
	assert_eq!(after[after.len() - 1], 200);
	assert!(clean(&dir));
}

// An ID3v1.1 tag with its title, artist, album, and comment padded with
// spaces. ID3v2.2.0 §A.2, ID3v1 Implementation, pads a short field with $00
// bytes, so this is a tag outside the documents.
fn spaced_tag(title: &str, artist: &str, album: &str) -> Vec<u8> {
	let field = |text: &str, size: usize| format!("{text:size$}").into_bytes();
	let old = [
		b"TAG",
		&field(title, 30)[..],
		&field(artist, 30),
		&field(album, 30),
		b"1990",
		&field("old comment", 28),
		&[0, 5, 17],
	]
	.concat();
	assert_eq!(old.len(), 128);
	old
}

#[test]
fn v1_spaces() {
	let dir = tmp("v1_spaces");
	let audio = fs::read(common::FIXTURE).unwrap();
	let values = |tags: &Tags| Field::ALL.map(|field| tags.field(field).text.clone());

	// A title, an artist, and an album padded with spaces show without the
	// spaces at their end. A space at the start is part of the text.
	let old = spaced_tag(" old title", "old artist", "old album");
	let file = mp3(dir.join("spaced.mp3"), b"", &old);
	let shown = [
		" old title",
		"old artist",
		"old album",
		"",
		"5",
		"",
		"1990",
		"Rock",
		"",
		"",
	];
	let read = Tags::read(&file);
	assert_eq!(read.locked, None);
	assert_eq!(values(&read), shown);

	// The first save writes them into the v2.4 tag as they show. The edit
	// is of a field the ID3v1 tag doesn't hold, so that tag keeps every
	// byte, the spaces too.
	tags::save(&file, &edits(&[(Field::Composer, "new composer")])).unwrap();
	let after = fs::read(&file).unwrap();
	let (version, end, saved) = frames(&after);
	assert_eq!((version, saved.len()), (4, 7));
	for (id, text) in [
		("TIT2", " old title"),
		("TPE1", "old artist"),
		("TALB", "old album"),
		("TRCK", "5"),
		("TDRC", "1990"),
		("TCON", "Rock"),
		("TCOM", "new composer"),
	] {
		assert_eq!(held(&saved, id), [text], "{id}");
	}
	assert!(after[end..] == [&audio[..], &old].concat());
	let mut shown = shown.map(String::from);
	shown[Field::Composer as usize] = "new composer".into();
	assert_eq!(values(&Tags::read(&file)), shown);
	assert!(clean(&dir));

	// A field of nothing but spaces shows empty, and the first save writes
	// no frame for it. Its bytes in the ID3v1 tag stay spaces.
	let old = spaced_tag("old title", "", "");
	let file = mp3(dir.join("blank.mp3"), b"", &old);
	let read = Tags::read(&file);
	assert_eq!(read.locked, None);
	assert_eq!(read.field(Field::Title).text, "old title");
	assert_eq!(read.field(Field::Artist).text, "");
	assert_eq!(read.field(Field::Album).text, "");
	tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
	let after = fs::read(&file).unwrap();
	let (_, end, saved) = frames(&after);
	assert_eq!(saved.len(), 4);
	assert_eq!(held(&saved, "TIT2"), ["new title"]);
	assert_eq!(held(&saved, "TPE1"), [""; 0]);
	assert_eq!(held(&saved, "TALB"), [""; 0]);
	let tail = &after[end + audio.len()..];
	assert_eq!(tail[3..12], b"new title"[..]);
	assert!(tail[12..33].iter().all(|byte| *byte == 0));
	assert!(tail[33..93].iter().all(|byte| *byte == b' '));
	assert!(tail[93..] == old[93..]);
	assert!(clean(&dir));
}

#[test]
fn v1_spaces_list() {
	let dir = tmp("v1_spaces_list");

	// The list reader gives the title, the artist, and the album of an
	// ID3v1 tag without the spaces at their end.
	let old = spaced_tag("old title", "old artist", "old album");
	let track = Track::read(&mp3(dir.join("spaced.mp3"), b"", &old));
	assert_eq!(track.title, "old title");
	assert_eq!(track.artist.as_deref(), Some("old artist"));
	assert_eq!(track.album.as_deref(), Some("old album"));

	// A field of nothing but spaces is no value, so the file name is the
	// title.
	let blank = spaced_tag("", "", "");
	let track = Track::read(&mp3(dir.join("blank.mp3"), b"", &blank));
	assert_eq!(track.title, "blank.mp3");
	assert_eq!((track.artist, track.album), (None, None));

	// A file that is no mp3 can end in an ID3v1 tag too, and its read-only
	// view shows that tag's comment. This one is eight frames of AAC with
	// no sound in them. Each frame's seven byte header says it is AAC LC at
	// 44100 Hz in two channels, 200 bytes long.
	let frame = [&[0xff, 0xf1, 0x50, 0x80, 0x19, 0x1f, 0xfc][..], &[0; 193]].concat();
	let file = dir.join("spaced.aac");
	fs::write(&file, [frame.repeat(8), old].concat()).unwrap();
	let read = Tags::read(&file);
	assert_eq!(read.format, "aac");
	assert_eq!(read.locked.as_deref(), Some(tags::NOT_MP3));
	for (field, text) in [
		(Field::Title, "old title"),
		(Field::Artist, "old artist"),
		(Field::Album, "old album"),
		(Field::Comment, "old comment"),
	] {
		assert_eq!(read.field(field).text, text, "{field:?}");
	}
	let track = Track::read(&file);
	assert_eq!(track.title, "old title");
	assert_eq!(track.artist.as_deref(), Some("old artist"));
	assert_eq!(track.album.as_deref(), Some("old album"));
}

#[test]
fn long_name() {
	let dir = tmp("long_name");
	// The longest name the system takes for a file. Most take 255 bytes,
	// and the system says so by refusing a longer one.
	let named = |length: usize| dir.join(format!("{}.mp3", "n".repeat(length - 4)));
	let length = (5..=255)
		.rev()
		.find(|length| fs::write(named(*length), b"").is_ok());
	let file = named(length.unwrap());
	// One byte more is no name at all, so a copy named after the file with
	// anything added could not be made.
	assert!(fs::write(named(length.unwrap() + 1), b"").is_err());
	mp3(file.clone(), &id3(3, 0, &rich(3)), b"");
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
	assert_eq!(Tags::read(&file).field(Field::Title).text, "new title");
	assert!(clean(&dir));
}

#[test]
fn copy_left() {
	let dir = tmp("copy_left");
	let file = mp3(dir.join("v3.mp3"), &id3(3, 0, &rich(3)), b"");
	// A folder of the copy's name is in the save's way, and the save can't
	// remove it. The file's reason starts with the copy's name, so an alert
	// that is cut at its right still shows it.
	let stray = copy_of(&file);
	fs::create_dir(&stray).unwrap();
	fs::write(stray.join("keep"), "kept").unwrap();
	let before = tree(&dir);
	let err = tags::save(&file, &edits(&[(Field::Title, "in the way")])).unwrap_err();
	let left = stray.file_name().unwrap().to_string_lossy();
	let left = tags::COPY_LEFT.replace("<name>", &left);
	match &err {
		tags::SaveError::File(name, why) => {
			assert_eq!(name, "v3.mp3");
			assert!(why.starts_with(&left), "{why}");
		}
		other => panic!("{other}"),
	}
	assert!(format!("{err:#}").starts_with(&format!("v3.mp3: {left}")));
	assert!(tree(&dir) == before);
}

#[cfg(unix)]
#[test]
fn save_bare_error() {
	use std::os::unix::fs::PermissionsExt;
	let dir = tmp("save_bare_error").join("shut");
	fs::create_dir(&dir).unwrap();
	let file = mp3(dir.join("v3.mp3"), &id3(3, 0, &rich(3)), b"");
	let mode = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
	// The folder takes no new file, so the save can't make its copy. The
	// file itself can still be written, so the save gets that far.
	mode(0o555);
	// File modes don't hold the superuser, whose save would land.
	if fs::write(dir.join("probe"), b"").is_ok() {
		mode(0o755);
		return;
	}
	let before = tree(&dir);
	let err = tags::save(&file, &edits(&[(Field::Title, "new title")]));
	let after = tree(&dir);
	// The mode goes back before anything can fail, so the next run can
	// clear the folder.
	mode(0o755);
	// The system's own error is the cause, and the reason leads with what
	// became of the save, as the save's own reasons do.
	match err.unwrap_err() {
		tags::SaveError::File(name, why) => {
			assert_eq!(name, "v3.mp3");
			let cause = why.strip_prefix("not saved, ");
			assert!(cause.is_some_and(|cause| !cause.is_empty()), "{why}");
		}
		other => panic!("{other}"),
	}
	assert!(after == before);
}

#[test]
fn v23_date() {
	let dir = tmp("v23_date");
	// ID3v2.3 §4.2.1, Text information frames - details. `TYER` is a year,
	// `TDAT` a day and a month as DDMM, and `TIME` an hour and a minute as
	// HHMM. This tag has a year and a time and no day.
	let tag = [
		text(3, "TIT2", "a title"),
		text(3, "TYER", "1999"),
		frame(3, "WOAR", b"http://example.com/a"),
		text(3, "TIME", "1234"),
		picture(3, PICTURE),
	]
	.concat();
	let file = mp3(dir.join("time.mp3"), &id3(3, 0, &tag), b"");
	let before = laid(&fs::read(&file).unwrap()).frames;
	assert_eq!(Tags::read(&file).locked, None);
	tags::save(&file, &edits(&[(Field::Date, "2001-02-03T10:20")])).unwrap();
	let after = fs::read(&file).unwrap();
	let saved = frames(&after).2;
	for (id, text) in [("TYER", "2001"), ("TDAT", "0302"), ("TIME", "1020")] {
		assert_eq!(held(&saved, id), [text], "{id}");
	}
	// The three frames of the date are the tag's only new ones, and each
	// other frame is as it was.
	let dated =
		|frame: &(String, Vec<u8>, Vec<u8>)| ["TYER", "TDAT", "TIME"].contains(&&frame.0[..]);
	let others = |frames: Vec<(String, Vec<u8>, Vec<u8>)>| {
		let other = frames.into_iter().filter(|frame| !dated(frame));
		other.collect::<Vec<_>>()
	};
	let after = laid(&after).frames;
	assert_eq!(after.len(), before.len() + 1);
	assert!(others(after) == others(before));
	let read = Tags::read(&file);
	assert_eq!(read.field(Field::Date).text, "2001-02-03T10:20");
	assert_eq!(read.field(Field::Title).text, "a title");
	assert!(clean(&dir));
}

#[test]
fn v22_date() {
	let dir = tmp("v22_date");
	// ID3v2.2.0 §4.2.1, Text information frames - details. `TYE` is a year,
	// `TDA` a day and a month as DDMM, `TIM` an hour and a minute as HHMM,
	// and `TRD` the recording dates as free text. A tag that holds the
	// first three shows the whole date.
	let dated = [
		text(2, "TT2", "a title"),
		text(2, "TYE", "1999"),
		text(2, "TDA", "2506"),
		text(2, "TIM", "1234"),
		text(2, "TRD", "4th-7th June, 12th June"),
		picture(2, PICTURE),
	]
	.concat();
	let file = mp3(dir.join("dated.mp3"), &id3(2, 0, &dated), b"");
	let read = Tags::read(&file);
	assert_eq!(read.locked, None);
	assert_eq!(read.field(Field::Date).text, "1999-06-25T12:34");
	// A typed date replaces the frames of the old one, `TRD` among them.
	tags::save(&file, &edits(&[(Field::Date, "2001-02-03T10:20")])).unwrap();
	let after = fs::read(&file).unwrap();
	let (version, _, saved) = frames(&after);
	assert_eq!(version, 2);
	for (id, text) in [("TYE", "2001"), ("TDA", "0302"), ("TIM", "1020")] {
		assert_eq!(held(&saved, id), [text], "{id}");
	}
	let ids: Vec<_> = saved.iter().map(|(id, _)| &id[..]).collect();
	assert_eq!(ids, ["TT2", "TYE", "TDA", "TIM", "PIC"]);
	assert_eq!(
		Tags::read(&file).field(Field::Date).text,
		"2001-02-03T10:20"
	);

	// The date lands on a tag that held none, and a shorter date writes the
	// frames it has parts for.
	let bare = [text(2, "TT2", "a title"), text(2, "TP1", "an artist")].concat();
	let file = mp3(dir.join("none.mp3"), &id3(2, 0, &bare), b"");
	tags::save(&file, &edits(&[(Field::Date, "2001-02-03T10:20")])).unwrap();
	let saved = frames(&fs::read(&file).unwrap()).2;
	for (id, text) in [("TYE", "2001"), ("TDA", "0302"), ("TIM", "1020")] {
		assert_eq!(held(&saved, id), [text], "{id}");
	}
	let read = Tags::read(&file);
	assert_eq!(read.field(Field::Date).text, "2001-02-03T10:20");
	assert_eq!(read.field(Field::Artist).text, "an artist");
	tags::save(&file, &edits(&[(Field::Date, "2002-03-04")])).unwrap();
	let saved = frames(&fs::read(&file).unwrap()).2;
	assert_eq!(
		(
			held(&saved, "TYE"),
			held(&saved, "TDA"),
			held(&saved, "TIM")
		),
		(vec!["2002".to_string()], vec!["0403".to_string()], vec![])
	);
	assert_eq!(Tags::read(&file).field(Field::Date).text, "2002-03-04");
	assert!(clean(&dir));

	// A date frame the date doesn't show is a row under its ID. `TRD` is one
	// in any tag. `TDA` is one with no year of four digits in front of it,
	// and `TIM` is one with no day.
	let trd = "4th-7th June, 12th June";
	for (name, held, date, rows) in [
		("trd.mp3", vec![("TRD", "1999")], "", vec![("TRD", "1999")]),
		(
			"tda.mp3",
			vec![("TDA", "2506"), ("TIM", "1234")],
			"",
			vec![("TDA", "2506"), ("TIM", "1234")],
		),
		(
			"tim.mp3",
			vec![("TYE", "1999"), ("TIM", "1234")],
			"1999",
			vec![("TIM", "1234")],
		),
		(
			"tye.mp3",
			vec![("TYE", "1999"), ("TDA", "2506"), ("TRD", trd)],
			"1999-06-25",
			vec![("TRD", trd)],
		),
	] {
		let held = held.iter().map(|(id, value)| text(2, id, value));
		let tag = [text(2, "TT2", "a title"), held.collect::<Vec<_>>().concat()].concat();
		let read = Tags::read(&mp3(dir.join(name), &id3(2, 0, &tag), b""));
		assert_eq!(read.locked, None, "{name}");
		assert_eq!(read.field(Field::Date).text, date, "{name}");
		let shown = read.rows.iter().map(|row| (&row.name[..], &row.text[..]));
		assert_eq!(shown.collect::<Vec<_>>(), rows, "{name}");
	}
}

// Eight frames of AAC with no sound in them, as `v1_spaces_list` builds
// them. Each frame's seven byte header says it is AAC LC at 44100 Hz in two
// channels, 200 bytes long.
fn aac() -> Vec<u8> {
	[&[0xff, 0xf1, 0x50, 0x80, 0x19, 0x1f, 0xfc][..], &[0; 193]]
		.concat()
		.repeat(8)
}

#[test]
fn trim_v2_kept() {
	let dir = tmp("trim_v2_kept");
	// ID3v2.3 §3.3, ID3v2 frame overview, has a string as characters in the
	// range $20 to $FF, so a space at a text's end is part of the text. Only
	// ID3v2.2.0 §A.2, ID3v1 Implementation, pads a field.
	let spaced = [text(3, "TIT2", "a title  "), text(3, "TPE1", "an artist ")];
	let tag = id3(3, 0, &spaced.concat());
	let track = Track::read(&mp3(dir.join("spaced.mp3"), &tag, b""));
	assert_eq!(track.title, "a title  ");
	assert_eq!(track.artist.as_deref(), Some("an artist "));

	// A file that is no mp3 keeps them too, in a list's row and in its
	// read-only view.
	let file = dir.join("spaced.aac");
	fs::write(&file, [tag, aac()].concat()).unwrap();
	let track = Track::read(&file);
	assert_eq!(track.title, "a title  ");
	assert_eq!(track.artist.as_deref(), Some("an artist "));
	let read = Tags::read(&file);
	assert_eq!(read.format, "aac");
	assert_eq!(read.locked.as_deref(), Some(tags::NOT_MP3));
	assert_eq!(read.field(Field::Title).text, "a title  ");
	assert_eq!(read.field(Field::Artist).text, "an artist ");
}

#[cfg(unix)]
#[test]
fn copy_dir_denied() {
	use std::os::unix::fs::PermissionsExt;
	let dir = tmp("copy_dir_denied").join("shut");
	fs::create_dir(&dir).unwrap();
	let file = mp3(dir.join("v3.mp3"), &id3(3, 0, &rich(3)), b"");
	let mode = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
	// As in `save_bare_error`, the folder takes no new file. The system
	// denies the save its copy there, a step before the save opens the copy
	// for writing.
	mode(0o555);
	// File modes don't hold the superuser, whose save would land.
	let Err(denied) = fs::write(dir.join("probe"), b"") else {
		mode(0o755);
		return;
	};
	let err = tags::save(&file, &edits(&[(Field::Title, "new title")]));
	mode(0o755);
	// Only the open of the copy gives the reason of a copy that can't be
	// written. Permission denied at any other step keeps the system's text.
	assert_eq!(denied.kind(), std::io::ErrorKind::PermissionDenied);
	match err.unwrap_err() {
		tags::SaveError::File(_, why) => {
			assert_eq!(why, format!("not saved, {denied}"));
			assert_ne!(why, tags::COPY_DENIED);
		}
		other => panic!("{other}"),
	}
}

#[test]
fn clear_comment_next() {
	let dir = tmp("clear_comment_next");
	// ID3v2.3 §4.11, Comments: a tag may hold more than one comment frame,
	// "but only one with the same language and content descriptor".
	// ID3v2.2.0 §4.11 and ID3v2.4.0-frames §4.10 say the same. These two
	// differ in their language, and neither has a description.
	for version in [2, 3, 4] {
		let (title, head) = if version == 2 {
			("TT2", 6)
		} else {
			("TIT2", 10)
		};
		let german = comment(version, "deu", "", "zweiter");
		let tag = [
			text(version, title, "a title"),
			comment(version, "eng", "", "a comment"),
			german.clone(),
		]
		.concat();
		let file = mp3(
			dir.join(format!("v{version}.mp3")),
			&id3(version, 0, &tag),
			b"",
		);
		// What the comment field shows, each row's text, and the body of
		// each comment frame in the file.
		let shown = || {
			let read = Tags::read(&file);
			assert_eq!(read.locked, None, "v2.{version}");
			let rows: Vec<_> = read.rows.iter().map(|row| row.text.clone()).collect();
			let saved = frames(&fs::read(&file).unwrap()).2;
			let comments = saved.into_iter().filter(|(id, _)| id.starts_with("COM"));
			let comments: Vec<_> = comments.map(|(_, body)| body).collect();
			(read.field(Field::Comment).text.clone(), rows, comments)
		};
		let (comment, rows, _) = shown();
		assert_eq!(
			(&comment[..], rows),
			("a comment", vec!["deu: zweiter".into()])
		);

		// A clear removes the comment the field shows. The German one keeps
		// its frame, and it is the field's comment now and no row.
		tags::save(&file, &edits(&[(Field::Comment, "")])).unwrap();
		let (comment, rows, comments) = shown();
		assert_eq!((&comment[..], rows), ("zweiter", vec![]), "v2.{version}");
		assert_eq!(comments, [&german[head..]], "v2.{version}");

		// A second clear removes that one, and the tag holds no comment.
		tags::save(&file, &edits(&[(Field::Comment, "")])).unwrap();
		let (comment, rows, comments) = shown();
		assert_eq!((&comment[..], rows), ("", vec![]), "v2.{version}");
		assert_eq!(comments, [&[][..]; 0], "v2.{version}");
		assert_eq!(Tags::read(&file).field(Field::Title).text, "a title");
		assert!(clean(&dir));
	}
}

#[test]
fn genre_lists() {
	let dir = tmp("genre_lists");
	// Each genre that ID3v2.3 Appendix A, Genre List from ID3v1, and the tag
	// reader's own list spell differently, letter case aside: its place in
	// both lists, Appendix A's name, and the reader's. The reader's names
	// are `GENRES` in its `id3/v1/constants.rs`, and its name for 78 has
	// U+2019 on each side of the n.
	let differ = [
		(29, "Jazz+Funk", "Jazz & Funk"),
		(40, "AlternRock", "Alternative Rock"),
		(64, "Native American", "Native US"),
		(67, "Psychadelic", "Psychedelic"),
		(69, "Showtunes", "Show tunes"),
		(78, "Rock & Roll", "Rock \u{2019}n\u{2019} Roll"),
		(85, "Bebob", "Bebop"),
		(123, "Acapella", "A cappella"),
	];
	let shown = |file: &Path| Tags::read(file).field(Field::Genre).text.clone();
	// A save of a typed genre: the ID3v1 tag's genre byte after it, the text
	// of the ID3v2 frame, and what the field shows.
	let saved = |typed: &str| {
		let tag = id3(3, 0, &text(3, "TIT2", "a title"));
		let file = mp3(dir.join("typed.mp3"), &tag, &old_tag("1990", 5, 17));
		tags::save(&file, &edits(&[(Field::Genre, typed)])).unwrap();
		let after = fs::read(&file).unwrap();
		let frame = held(&frames(&after).2, "TCON");
		(after[after.len() - 1], frame.concat(), shown(&file))
	};

	// Either spelling writes the genre's place to the ID3v1 tag. The frame
	// holds the name as typed, and a name held as text shows as it is.
	for (byte, old, new) in differ {
		for typed in [old, new] {
			let all = (byte, typed.to_string(), typed.to_string());
			assert_eq!(saved(typed), all, "{typed}");
		}
	}
	let (_, bebob, bebop) = differ[6];
	let named =
		|name: &str, genre: &str| mp3(dir.join(name), &id3(3, 0, &text(3, "TCON", genre)), b"");
	assert_eq!(shown(&named("text.mp3", bebop)), bebop);

	// ID3v2.3 §4.2.1, Text information frames - details: a reference is "("
	// and a number from the list of Appendix A and ")". A reference to 85
	// shows by Appendix A's name, and so does a typed 85.
	assert_eq!(shown(&named("ref.mp3", "(85)")), bebob);
	assert_eq!(saved("85"), (85, "85".into(), bebob.into()));
	// A file that is no mp3 shows the genre byte of its ID3v1 tag by that
	// name too.
	let file = dir.join("old.aac");
	fs::write(&file, [aac(), old_tag("1990", 5, 85)].concat()).unwrap();
	assert_eq!(Tags::read(&file).format, "aac");
	assert_eq!(shown(&file), bebob);

	// The reader's list goes on past the 126 names of Appendix A, and its
	// 132 is `BritPop`. The genre byte is a place in Appendix A's list, so
	// that name writes $FF, which is no genre, and the frame holds it as
	// typed. A reference to 132 shows by the reader's name, because Appendix
	// A has none.
	let past = "BritPop";
	assert_eq!(saved(past), (0xff, past.into(), past.into()));
	assert_eq!(shown(&named("past.mp3", "(132)")), past);
}

#[test]
fn list_walker() {
	let dir = tmp("list_walker");
	// A list's row of an mp3. The tag screen gives the same title, artist,
	// album, and length for the file.
	let row = |name: &str, tag: &[u8]| {
		let file = mp3(dir.join(name), tag, b"");
		let (track, read) = (Track::read(&file), Tags::read(&file));
		let shown = [Field::Title, Field::Artist, Field::Album].map(|field| {
			let text = read.field(field).text.clone();
			Some(text).filter(|text| !text.is_empty())
		});
		let listed = [Some(track.title.clone()), track.artist.clone(), track.album];
		assert_eq!((listed, track.length), (shown, read.length), "{name}");
		(track.title, track.artist, track.length.as_secs_f64())
	};

	// The tag of `itunes.mp3` in `sloppy`. ID3v2.4.0-structure §4, ID3v2
	// frame overview, has a frame's size as a synchsafe integer, and here
	// each is a plain number, as old iTunes wrote them. `frame` builds a
	// v2.3 frame with the same header and the plain number.
	let cover = [&b"\0image/png\0\x03\0"[..], &[0xaa; 287]].concat();
	let short = [&b"o\0"[..], &[0xbb; 198]].concat();
	let tag = [
		text(4, "TIT2", "a title"),
		frame(3, "APIC", &cover),
		frame(3, "PRIV", &short),
		text(4, "TPE1", "an artist"),
		text(4, "TALB", "an album"),
		vec![0; 16],
	]
	.concat();
	let file = mp3(dir.join("itunes.mp3"), &id3(4, 0, &tag), b"");
	let track = Track::read(&file);
	assert_eq!(track.title, "a title");
	assert_eq!(track.artist.as_deref(), Some("an artist"));
	assert_eq!(track.album.as_deref(), Some("an album"));
	row("itunes.mp3", &id3(4, 0, &tag));

	// ID3v2.2.0 §4.2.1, Text information frames - details. `TRD` holds the
	// recording dates as free text, which the tag reader takes for a
	// timestamp. The fixture is one second of audio.
	let tag = [
		text(2, "TT2", "a title"),
		text(2, "TP1", "an artist"),
		text(2, "TRD", "4th-7th June, 12th June"),
	]
	.concat();
	let (title, artist, length) = row("trd.mp3", &id3(2, 0, &tag));
	assert_eq!(
		(&title[..], artist.as_deref()),
		("a title", Some("an artist"))
	);
	assert!((0.9..=1.2).contains(&length), "length {length}");

	// A tag behind $00 bytes is read in a row as it is on the tag screen.
	let pair = [text(3, "TIT2", "a title"), text(3, "TPE1", "an artist")].concat();
	let late = [&[0; 40][..], &id3(3, 0, &pair)].concat();
	let (title, artist, length) = row("late.mp3", &late);
	assert_eq!(
		(&title[..], artist.as_deref()),
		("a title", Some("an artist"))
	);
	assert!((0.9..=1.2).contains(&length), "length {length}");

	// An mp3 with neither ID3 tag has no fields on the tag screen, and its
	// row shows another tag's title, as it did before a row was read
	// through the walk. No document among this repo's sources holds the APE
	// tag, so this one is as the reader's `ape/tag/read.rs` takes it. An
	// item is the size of its value and its flags, each four bytes with the
	// low byte first, its key and $00, and its value. The footer is
	// "APETAGEX", the version 2000, the size of the items and the footer,
	// the count of items, and the flags, in four bytes each, and eight $00
	// bytes.
	let item = [&7u32.to_le_bytes()[..], &[0; 4], b"Title\0a title"].concat();
	let size = u32::try_from(item.len() + 32).unwrap().to_le_bytes();
	let sizes = [2000u32.to_le_bytes(), size, 1u32.to_le_bytes()].concat();
	let ape = [&item[..], b"APETAGEX", &sizes, &[0; 12]].concat();
	let file = mp3(dir.join("ape.mp3"), b"", &ape);
	assert_eq!(Track::read(&file).title, "a title");
	assert_eq!(Tags::read(&file).field(Field::Title).text, "");
}

#[test]
fn list_display() {
	let dir = tmp("list_display");
	// ID3v2.4.0-frames §4.2, Text information frames, has the values of a
	// text as a list that $00 separates. The tag screen shows them joined by
	// ` / `, and a line break as a space, and a list's row shows the same.
	let tag = [text(4, "TIT2", "one\ntwo"), text(4, "TPE1", "one\0two")].concat();
	let tag = id3(4, 0, &tag);
	let file = mp3(dir.join("many.mp3"), &tag, b"");
	let (track, read) = (Track::read(&file), Tags::read(&file));
	assert_eq!(track.title, "one two");
	assert_eq!(track.artist.as_deref(), Some("one / two"));
	assert_eq!(read.field(Field::Title).text, "one two");
	assert_eq!(read.field(Field::Artist).text, "one / two");

	// The read-only view of a file that is no mp3 shows the first value and
	// the line break as a space, and so does its row.
	let file = dir.join("many.aac");
	fs::write(&file, [tag, aac()].concat()).unwrap();
	let (track, read) = (Track::read(&file), Tags::read(&file));
	assert_eq!(read.format, "aac");
	assert_eq!(track.title, "one two");
	assert_eq!(track.artist.as_deref(), Some("one"));
	assert_eq!(read.field(Field::Title).text, "one two");
	assert_eq!(read.field(Field::Artist).text, "one");
}

#[test]
fn v1_break_save() {
	let dir = tmp("v1_break_save");
	// ID3v2.2.0 §A.2, ID3v1 Implementation, has a string field as
	// ISO-Latin 1 data and says nothing of a line break in one. This title
	// holds one, so it shows with a space there and can't be edited.
	let mut old = old_tag("1990", 5, 17);
	assert_eq!(old[3..12], b"old title"[..]);
	old[6] = b'\n';
	let file = mp3(dir.join("old.mp3"), b"", &old);
	let title = |file: &Path| Tags::read(file).field(Field::Title).clone();
	let locked = Some(tags::LINE_BREAK);
	assert_eq!(
		(title(&file).text, title(&file).locked),
		("old title".into(), locked)
	);

	// The first save carries each value into the new v2.4 tag as it shows,
	// so the title's frame holds the space. ID3v2.4.0-structure §4, ID3v2
	// frame overview: "If nothing else is said newline character is
	// forbidden", and ID3v2.4.0-frames §4.2, Text information frames, says
	// nothing else of a text frame.
	tags::save(&file, &edits(&[(Field::Album, "new album")])).unwrap();
	let after = fs::read(&file).unwrap();
	let (version, _, saved) = frames(&after);
	assert_eq!(
		(version, held(&saved, "TIT2")),
		(4, vec!["old title".into()])
	);
	// The ID3v1 tag keeps the line break, and the title is read from the new
	// tag, so it can be edited from now on.
	assert_eq!(
		after[after.len() - 125..after.len() - 116],
		b"old\ntitle"[..]
	);
	assert_eq!(
		(title(&file).text, title(&file).locked),
		("old title".into(), None)
	);
	tags::save(&file, &edits(&[(Field::Title, "new title")])).unwrap();
	assert_eq!(title(&file).text, "new title");
	assert!(clean(&dir));
}

// What the comment field shows of `file`, each row's text, and the body of
// each comment frame the file holds.
fn commented(file: &Path) -> (String, Vec<String>, Vec<Vec<u8>>) {
	let read = Tags::read(file);
	assert_eq!(read.locked, None, "{}", file.display());
	let rows = read.rows.iter().map(|row| row.text.clone()).collect();
	let saved = frames(&fs::read(file).unwrap()).2;
	let comments = saved.into_iter().filter(|(id, _)| id.starts_with("COM"));
	let comments = comments.map(|(_, body)| body).collect();
	(read.field(Field::Comment).text.clone(), rows, comments)
}

#[test]
fn clear_comment_repeat() {
	let dir = tmp("clear_comment_repeat");
	// ID3v2.3 §4.11, Comments, allows "only one with the same language and
	// content descriptor", and each of these tags repeats a language with no
	// description. The tag reader keeps one frame of such a set, the last or
	// the one with a text, and puts it behind every frame it read before. So
	// the comment it shows first need not be the tag's first frame. Each case
	// is three comments, the field and the row before a clear, the field
	// after it, and which two frames the clear leaves.
	let cases = [
		(
			"first",
			[("eng", "first"), ("deu", "zweiter"), ("eng", "third")],
			("zweiter", "eng: third"),
			("third", [0, 2]),
		),
		(
			"empty",
			[("eng", "first"), ("deu", "zweiter"), ("eng", "")],
			("zweiter", "eng: first"),
			("first", [0, 2]),
		),
		(
			"later",
			[("eng", "first"), ("deu", "zweiter"), ("deu", "dritter")],
			("first", "deu: dritter"),
			("dritter", [1, 2]),
		),
	];
	let clear = edits(&[(Field::Comment, "")]);
	for version in [2, 3, 4] {
		let (title, head) = if version == 2 {
			("TT2", 6)
		} else {
			("TIT2", 10)
		};
		let body =
			|language: &str, said: &str| comment(version, language, "", said)[head..].to_vec();
		let tagged = |name: &str, held: [(&str, &str); 3]| {
			let held = held.map(|(language, said)| comment(version, language, "", said));
			let tag = [text(version, title, "a title"), held.concat()].concat();
			let name = format!("{name}-v{version}.mp3");
			mp3(dir.join(name), &id3(version, 0, &tag), b"")
		};
		for (name, held, (shown, row), (next, left)) in cases {
			let file = tagged(name, held);
			let bodies = held.map(|(language, said)| body(language, said));
			let all = (shown.into(), vec![row.into()], bodies.to_vec());
			assert_eq!(commented(&file), all, "{name}, v2.{version}");

			// A clear removes the comment the field shows, with every frame of
			// its language, and no frame of the other language. The other
			// language's comment is the field's now and no row.
			tags::save(&file, &clear).unwrap();
			let left = left.map(|at| bodies[at].clone()).to_vec();
			let all = (next.into(), vec![], left);
			assert_eq!(commented(&file), all, "{name}, v2.{version}");

			// A second clear removes that one, and the tag holds no comment.
			tags::save(&file, &clear).unwrap();
			let none = (String::new(), vec![], vec![]);
			assert_eq!(commented(&file), none, "{name}, v2.{version}");
			assert_eq!(Tags::read(&file).field(Field::Title).text, "a title");
		}

		// A typed comment takes the place of the one the field shows and
		// keeps its language. The frames of the other language stay.
		let (name, held, _, _) = cases[0];
		let file = tagged(name, held);
		tags::save(&file, &edits(&[(Field::Comment, "typed")])).unwrap();
		let bodies = vec![
			body("eng", "first"),
			body("deu", "typed"),
			body("eng", "third"),
		];
		let all = ("typed".into(), vec!["eng: third".into()], bodies);
		assert_eq!(commented(&file), all, "typed, v2.{version}");
		assert!(clean(&dir));
	}
}

#[test]
fn genre_past_125_other() {
	let dir = tmp("genre_past_125_other");
	// ID3v2.3 Appendix A, Genre List from ID3v1, ends with Dance Hall at
	// 125. The tag reader's list goes on to 191, and a byte past Appendix
	// A's end names no genre. A file that is no mp3 shows none for it, as
	// `v1_only` has an mp3 with only an ID3v1 tag show none.
	for (byte, name) in [(125, "Dance Hall"), (126, ""), (191, ""), (255, "")] {
		let file = dir.join(format!("genre{byte}.aac"));
		fs::write(&file, [aac(), old_tag("1990", 5, byte)].concat()).unwrap();
		let read = Tags::read(&file);
		assert_eq!(read.format, "aac");
		assert_eq!(read.field(Field::Title).text, "old title", "{byte}");
		assert_eq!(read.field(Field::Genre).text, name, "{byte}");
	}
}

// One chunk of an AIFF or a WAV file: a four character ID, the size of the
// content in four bytes, and the content, with a $00 byte behind a content
// of odd length. `big` says the size has its high byte first. No document
// among this repo's sources holds either file, so `aiff` and `wav` build
// them as the tag reader's `iff/chunk.rs`, `iff/aiff/read.rs`, and
// `iff/wav/read.rs` take them.
fn chunk(id: &[u8; 4], big: bool, content: &[u8]) -> Vec<u8> {
	let size = u32::try_from(content.len()).unwrap();
	let size = if big {
		size.to_be_bytes()
	} else {
		size.to_le_bytes()
	};
	[id, &size[..], content, &[0][..content.len() % 2]].concat()
}

// An AIFF file with no sound in it and the ID3v2 tag `tag` in an `ID3 `
// chunk. It is "FORM", the size of what follows, "AIFF", and the chunks,
// with each number's high byte first. `COMM` says two channels, eight
// sample frames, and 16 bits to a sample, at a rate of 44100 Hz as an 80 bit
// float. `SSND` is an offset and a block size of four bytes each, and the
// samples.
fn aiff(tag: &[u8]) -> Vec<u8> {
	let rate = [0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0];
	let common = [&[0, 2, 0, 0, 0, 8, 0, 16][..], &rate].concat();
	let chunks = [
		chunk(b"COMM", true, &common),
		chunk(b"SSND", true, &[0; 8 + 8 * 2 * 2]),
		chunk(b"ID3 ", true, tag),
	]
	.concat();
	let size = u32::try_from(4 + chunks.len()).unwrap().to_be_bytes();
	[&b"FORM"[..], &size, b"AIFF", &chunks].concat()
}

// A WAV file with no sound in it and the ID3v2 tag `tag` in an `id3 `
// chunk. It is "RIFF", the size of what follows, "WAVE", and the chunks,
// with each number's low byte first. `fmt ` says format 1, which is PCM, two
// channels, 44100 Hz, 176400 bytes a second, four bytes to a sample frame,
// and 16 bits to a sample. `data` is eight sample frames.
fn wav(tag: &[u8]) -> Vec<u8> {
	let format = [
		&1u16.to_le_bytes()[..],
		&2u16.to_le_bytes(),
		&44100u32.to_le_bytes(),
		&176_400u32.to_le_bytes(),
		&4u16.to_le_bytes(),
		&16u16.to_le_bytes(),
	]
	.concat();
	let chunks = [
		chunk(b"fmt ", false, &format),
		chunk(b"data", false, &[0; 8 * 2 * 2]),
		chunk(b"id3 ", false, tag),
	]
	.concat();
	let size = u32::try_from(4 + chunks.len()).unwrap().to_le_bytes();
	[&b"RIFF"[..], &size, b"WAVE", &chunks].concat()
}

#[test]
fn genre_other_formats() {
	let dir = tmp("genre_other_formats");
	// ID3v2.3 §4.2.1, Text information frames - details: a reference is "("
	// and a number from the list of Appendix A and ")". Appendix A, Genre
	// List from ID3v1, has `Bebob` as genre 85, and the tag reader's own
	// list has `Bebop` there. The read-only view of a file that is no mp3
	// shows a reference and a bare number by Appendix A's name, as an mp3
	// does, and a name the frame holds as text as it is.
	for (held, shown) in [("(85)", "Bebob"), ("85", "Bebob"), ("Bebop", "Bebop")] {
		let tag = [text(3, "TIT2", "a title"), text(3, "TCON", held)].concat();
		let tag = id3(3, 0, &tag);
		let files = [
			("aac", [&tag[..], &aac()].concat()),
			("aiff", aiff(&tag)),
			("wav", wav(&tag)),
		];
		for (format, bytes) in files {
			let file = dir.join(format!("genre.{format}"));
			fs::write(&file, bytes).unwrap();
			let read = Tags::read(&file);
			assert_eq!(read.format, format);
			assert_eq!(read.locked.as_deref(), Some(tags::NOT_MP3));
			assert_eq!(read.field(Field::Title).text, "a title", "{format}");
			assert_eq!(read.field(Field::Genre).text, shown, "{format}, {held}");
		}
	}
}
