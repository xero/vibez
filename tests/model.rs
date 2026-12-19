//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

mod common;

use std::{fs, path::Path};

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
