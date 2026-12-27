//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	fs,
	path::{Path, PathBuf},
	process::{Command, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_vibez");

/// The built binary, cut off from the settings, the playlists, and the home
/// folder of whoever runs the suite. Windows takes the home folder from
/// `USERPROFILE`, and macOS and Linux take it from `HOME`. Removing one of
/// them or `APPDATA` isn't enough, because the real folder then comes from
/// the user's record, or on Windows from the system. So all three name a
/// folder that no test writes into.
fn vibez() -> Command {
	let nobody = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nobody");
	let mut cmd = Command::new(BIN);
	cmd.stdin(Stdio::null())
		.env_remove("XDG_CONFIG_HOME")
		.env_remove("XDG_DATA_HOME")
		.env("HOME", &nobody)
		.env("USERPROFILE", &nobody)
		.env("APPDATA", &nobody);
	cmd
}

fn write(file: PathBuf, text: &str) -> PathBuf {
	fs::create_dir_all(file.parent().unwrap()).unwrap();
	fs::write(&file, text).unwrap();
	file
}

/// The run fails, standard error names `file` and holds every needle, and
/// standard output is empty, so the terminal was never touched.
fn fails(cmd: &mut Command, file: &Path, needles: &[&str]) {
	let out = cmd.output().unwrap();
	let err = String::from_utf8(out.stderr).unwrap();
	assert!(!out.status.success(), "{cmd:?} succeeded");
	assert!(out.stdout.is_empty(), "{cmd:?} wrote to standard output");
	for needle in [&*file.display().to_string()].iter().chain(needles) {
		assert!(err.contains(needle), "{needle:?} is missing from: {err}");
	}
}

#[test]
fn config_errors_and_path() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("cli");
	let _ = fs::remove_dir_all(&dir);
	// Each fault sits on line 2.
	let broken = "[pane]\npadding = \n";
	let unknown = "[pane]\npaddding = 1\n";

	// The flag reads the file it names, in each of its forms.
	let file = write(dir.join("broken.toml"), broken);
	fails(
		vibez().arg(format!("--config={}", file.display())),
		&file,
		&["line 2"],
	);
	let file = write(dir.join("unknown.toml"), unknown);
	fails(
		vibez().arg("--config").arg(&file),
		&file,
		&["line 2", "paddding"],
	);

	// Only the default file may be missing.
	let file = dir.join("missing.toml");
	fails(vibez().arg("-c").arg(&file), &file, &[]);

	// A valid file opens the TUI, which no test can watch. So a broken file
	// at each default path proves which file the binary reads.
	#[cfg(not(windows))]
	{
		let xdg = dir.join("xdg");
		let file = write(xdg.join("vibez").join("settings.toml"), broken);
		fails(vibez().env("XDG_CONFIG_HOME", &xdg), &file, &["line 2"]);

		let home = dir.join("home");
		let file = write(
			home.join(".config").join("vibez").join("settings.toml"),
			unknown,
		);
		fails(vibez().env("HOME", &home), &file, &["line 2", "paddding"]);
	}
	#[cfg(windows)]
	{
		let appdata = dir.join("appdata");
		let file = write(appdata.join("vibez").join("settings.toml"), broken);
		fails(vibez().env("APPDATA", &appdata), &file, &["line 2"]);
	}
}

#[test]
fn help_and_version() {
	// The synopsis holds the path the binary was run by.
	let help = format!(
		"\
Usage: {BIN} [OPTION]... [PATH]...
Play mp3s in a terminal.

Each PATH is a file, directory of files, or a playlist.

Options:
  -a, --add=NAME       add each PATH to the end of playlist NAME and exit
  -c, --config=FILE    read settings from FILE
  -d, --delete=NAME    delete playlist NAME and exit
  -l, --list           list the playlists and exit
  -n, --new=NAME       make playlist NAME from each PATH and exit
  -p, --playlist=NAME  start with playlist NAME as the queue
  -s, --show=NAME      list the tracks of playlist NAME and exit
  -h, --help           display this help and exit
  -V, --version        output version information and exit

Report bugs to: https://github.com/xero/vibez/security/advisories
vibez home page: <https://github.com/xero/vibez>

Licensed MIT . MMXXVI . xero harrison . https://x-e.ro
"
	);
	let version = "\
vibez 0.1.0
Licensed MIT . MMXXVI . xero harrison . https://x-e.ro
";
	for (flag, text) in [
		("--help", help.as_str()),
		("-h", help.as_str()),
		("--version", version),
		("-V", version),
	] {
		let out = vibez().arg(flag).output().unwrap();
		assert!(out.status.success(), "{flag} failed");
		assert_eq!(String::from_utf8(out.stdout).unwrap(), text, "{flag}");
		assert!(out.stderr.is_empty(), "{flag} wrote to standard error");
	}

	// The help text is written by hand, so every option clap parses must
	// have its row there.
	for arg in vibez::cli::command(BIN)
		.get_arguments()
		.filter(|arg| !arg.is_positional())
	{
		let (short, long) = (arg.get_short().unwrap(), arg.get_long().unwrap());
		let mut row = format!("\n  -{short}, --{long}");
		if arg.get_action().takes_values() {
			row += &format!("={}", arg.get_value_names().unwrap()[0]);
		}
		assert!(
			help.contains(&format!("{row}  ")),
			"no help row for --{long}"
		);
	}
}

#[test]
fn paths() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("paths");
	let _ = fs::remove_dir_all(&dir);

	// The synopsis holds the path the binary was run by and the operand,
	// and one paragraph before the options says what a PATH is.
	let out = vibez().arg("--help").output().unwrap();
	let help = String::from_utf8(out.stdout).unwrap();
	assert_eq!(
		help.lines().take(6).collect::<Vec<_>>(),
		[
			&*format!("Usage: {BIN} [OPTION]... [PATH]..."),
			"Play mp3s in a terminal.",
			"",
			"Each PATH is a file, directory of files, or a playlist.",
			"",
			"Options:",
		]
	);

	// A path that doesn't exist is an error before the terminal is taken,
	// whether the command line names it or the settings do.
	let missing = dir.join("missing.mp3");
	fails(vibez().arg(&missing), &missing, &[]);
	fails(vibez().arg(&dir).arg(&missing), &dir, &[]);
	let library = dir.join("library");
	let file = write(
		dir.join("settings.toml"),
		&format!("[library]\npath = '{}'\n", library.display()),
	);
	fails(vibez().arg("--config").arg(&file), &library, &[]);
}

#[test]
fn playlist_flags() {
	// The path takes the form vibez writes one in, and that form folds a
	// `//` in the target folder's path.
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("playlist_flags");
	let _ = fs::remove_dir_all(&dir);
	// Every run but one names this playlist folder in its settings. Nothing
	// has made the folder yet.
	let lists = dir.join("lists");
	let config = write(
		dir.join("settings.toml"),
		&format!("[library]\nplaylists = '{}'\n", lists.display()),
	);
	let music = dir.join("music");
	let [a, b, z] = [music.join("a.mp3"), music.join("b.mp3"), dir.join("z.mp3")];
	for file in [&a, &b, &z] {
		write(file.clone(), "");
	}
	let missing = dir.join("missing.mp3");
	let arg = |path: &Path| path.to_str().unwrap().to_owned();
	let (a_, b_, z_, music_, missing_) = (arg(&a), arg(&b), arg(&z), arg(&music), arg(&missing));
	// A file outside the folder stands in for what a name must never reach.
	let outside = write(dir.join("out.m3u8"), "kept\n");

	// The exit status, standard output, and standard error of one run.
	let run = |args: &[&str]| {
		let out = vibez()
			.arg("--config")
			.arg(&config)
			.args(args)
			.output()
			.unwrap();
		let text = |bytes| String::from_utf8(bytes).unwrap();
		(out.status.code(), text(out.stdout), text(out.stderr))
	};
	let ok = |args: &[&str], stdout: &str| {
		let (code, out, err) = run(args);
		assert_eq!((code, &*out, &*err), (Some(0), stdout, ""), "{args:?}");
	};
	// A failed run prints nothing to standard output. Status 1 is vibez's
	// own error, and status 2 is a usage error in clap's own text.
	let fails = |args: &[&str], status: i32| {
		let (code, out, err) = run(args);
		assert_eq!((code, &*out), (Some(status), ""), "{args:?}: {err}");
		let start = if status == 1 { "vibez: " } else { "error: " };
		assert!(err.starts_with(start), "{args:?}: {err}");
	};
	let lines = |paths: &[&Path]| -> String {
		paths
			.iter()
			.map(|path| format!("{}\n", path.display()))
			.collect()
	};
	// The files in the playlist folder with their text, and the file
	// outside it.
	let state = || {
		let mut files: Vec<_> = fs::read_dir(&lists)
			.unwrap()
			.map(|entry| entry.unwrap().path())
			.map(|path| (path.clone(), fs::read_to_string(path).unwrap()))
			.collect();
		files.sort();
		(files, fs::read_to_string(&outside).unwrap())
	};

	// With no folder there are no playlists, and listing them makes none.
	ok(&["--list"], "");
	assert!(!lists.exists());

	// `--new` makes the list from each PATH, and a folder gives the audio
	// files under it. With no PATH the list is empty.
	ok(&["--new", "mix", &z_, &music_], "");
	ok(&["-n", "empty"], "");
	assert_eq!(
		state().0,
		[
			(lists.join("empty.m3u8"), String::new()),
			(lists.join("mix.m3u8"), lines(&[&z, &a, &b])),
		]
	);
	ok(&["--list"], "empty\nmix\n");
	ok(&["-l"], "empty\nmix\n");
	ok(&["--show", "mix"], &lines(&[&z, &a, &b]));
	ok(&["-s", "empty"], "");

	// `--add` puts each PATH at the end, and `--delete` doesn't ask.
	ok(&["--add=mix", &a_], "");
	ok(&["-a", "empty", &b_, &z_], "");
	ok(&["--show=mix"], &lines(&[&z, &a, &b, &a]));
	ok(&["-s", "empty"], &lines(&[&b, &z]));
	ok(&["--delete", "empty"], "");
	ok(&["-n", "gone"], "");
	ok(&["-d", "gone"], "");
	ok(&["--list"], "mix\n");

	// From here no run changes a file.
	let before = state();

	// A missing playlist, a name that exists, a refused name, and a PATH
	// that can't be read. `--playlist` fails before the terminal is taken.
	for args in [
		&["--show", "nope"][..],
		&["--add", "nope", &z_],
		&["--delete", "nope"],
		&["--playlist", "nope"],
		&["--new", "mix", &z_],
		&["--new", "../out", &z_],
		&["--show", "../out"],
		&["--delete", "../out"],
		&["--new", ""],
		&["--new", "fresh", &missing_],
		&["--add", "mix", &missing_],
	] {
		fails(args, 1);
	}

	// Two of the six flags together, `--add` with no PATH, and a PATH given
	// to a flag that takes none.
	for args in [
		&["--list", "--show", "mix"][..],
		&["--new", "fresh", "--add", "mix", &z_],
		&["--delete", "mix", "--playlist", "mix"],
		&["--add", "mix"],
		&["--list", &z_],
		&["--show", "mix", &z_],
		&["--delete", "mix", &z_],
		&["--playlist", "mix", &z_],
	] {
		fails(args, 2);
	}
	// `--playlist nope` stopped at the missing playlist, and not at a terminal
	// it couldn't take.
	let (_, _, err) = run(&["--playlist", "nope"]);
	assert!(err.contains(r#"no playlist named "nope""#), "{err}");
	assert_eq!(state(), before);

	// With no `[library] playlists` key, the folder is `vibez/playlists` in
	// the data folder.
	let data = dir.join("data");
	write(data.join("vibez").join("playlists").join("found.m3u8"), "");
	let mut cmd = vibez();
	#[cfg(not(windows))]
	cmd.env("XDG_DATA_HOME", &data)
		.env("XDG_CONFIG_HOME", dir.join("xdg"));
	#[cfg(windows)]
	cmd.env("APPDATA", &data);
	let out = cmd.arg("--list").output().unwrap();
	assert!(out.status.success() && out.stderr.is_empty());
	assert_eq!(String::from_utf8(out.stdout).unwrap(), "found\n");

	// The queue for `--playlist NAME` is the playlist's entries, in the
	// file's order. With no playlist the paths and the library folder pick
	// it, as before.
	let pick = |paths, playlist, library| vibez::model::pick(paths, playlist, library, false);
	assert_eq!(
		pick(&[], Some((&lists, "mix")), Some(&music)).unwrap().0,
		[&*z, &*a, &*b, &*a]
	);
	assert_eq!(pick(&[], None, Some(&music)).unwrap().0, [&*a, &*b]);
	assert_eq!(pick(std::slice::from_ref(&z), None, None).unwrap().0, [&*z]);
}

#[test]
fn name_first() {
	// The path takes the form vibez writes one in, and that form folds a
	// `//` in the target folder's path.
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("name_first");
	let _ = fs::remove_dir_all(&dir);
	let lists = dir.join("lists");
	let config = write(
		dir.join("settings.toml"),
		&format!("[library]\nplaylists = '{}'\n", lists.display()),
	);
	let z = write(dir.join("z.mp3"), "");
	let line = format!("{}\n", z.display());
	let mix = write(lists.join("mix.m3u8"), &line);
	let missing = dir.join("missing.mp3");
	// The exit status, standard output, and standard error of one run.
	let run = |flag: &str, name: &str, path: &Path| {
		let out = vibez()
			.arg("--config")
			.arg(&config)
			.args([flag, name])
			.arg(path)
			.output()
			.unwrap();
		let text = |bytes| String::from_utf8(bytes).unwrap();
		(out.status.code(), text(out.stdout), text(out.stderr))
	};

	// Each name is at fault: `--new` gets one that is refused and one that is
	// taken, and `--add` gets one that is refused and one with no playlist.
	// The PATH is at fault too, and the reason is still the name's, the same
	// one a good PATH gets.
	for (flag, name) in [
		("--new", "../out"),
		("--new", "mix"),
		("--add", "../out"),
		("--add", "nope"),
	] {
		let (code, out, err) = run(flag, name, &missing);
		assert_eq!((code, &*out), (Some(1), ""), "{flag} {name}: {err}");
		assert!(err.contains(&format!("{name:?}")), "{flag} {name}: {err}");
		assert!(!err.contains("missing.mp3"), "{flag} {name}: {err}");
		assert_eq!(err, run(flag, name, &z).2, "{flag} {name}");
	}

	// No run wrote a file.
	let files: Vec<_> = fs::read_dir(&lists)
		.unwrap()
		.map(|entry| entry.unwrap().path())
		.collect();
	assert_eq!(files, [&*mix]);
	assert_eq!(fs::read_to_string(&mix).unwrap(), line);
	assert!(!dir.join("out.m3u8").exists());
}

#[test]
fn cli_name_text() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("cli_name_text");
	let _ = fs::remove_dir_all(&dir);
	let lists = dir.join("lists");
	let config = write(
		dir.join("settings.toml"),
		&format!("[library]\nplaylists = '{}'\n", lists.display()),
	);
	write(lists.join("mix.m3u8"), "");
	// Standard error of `--new NAME`, which fails with status 1.
	let new = |name: &str| {
		let out = vibez()
			.arg("--config")
			.arg(&config)
			.args(["--new", name])
			.output()
			.unwrap();
		assert_eq!(out.status.code(), Some(1), "{name}");
		assert!(out.stdout.is_empty(), "{name}");
		String::from_utf8(out.stderr).unwrap()
	};

	// The command line names the playlist first for a refused name, and
	// inside the reason for a taken one. The TUI's alert words both the other
	// way round, and these texts stay as they are.
	assert_eq!(
		new("../out"),
		"vibez: \"../out\" can't be a playlist's name\n"
	);
	assert_eq!(new(""), "vibez: \"\" can't be a playlist's name\n");
	assert_eq!(
		new("mix"),
		"vibez: a playlist named \"mix\" already exists\n"
	);
}

#[test]
fn locked_list() {
	// The path takes the form vibez writes one in, and that form folds a
	// `//` in the target folder's path.
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("locked_list");
	let _ = fs::remove_dir_all(&dir);
	let (lists, library) = (dir.join("lists"), dir.join("library"));
	// The playlist holds one relative entry. Its file is under the library
	// folder and not beside the playlist.
	let mix = write(lists.join("mix.m3u8"), "far.mp3\n");
	let far = write(library.join("far.mp3"), "");
	let z = write(dir.join("z.mp3"), "");
	// The settings file accepts the color key for a missing track. Only the
	// second file names the library folder.
	let bare = format!(
		"[colors]\nlist_missing = 'red'\n\n[library]\nplaylists = '{}'\n",
		lists.display()
	);
	let found = format!("{bare}path = '{}'\n", library.display());
	let [bare, found] = [("bare.toml", bare), ("found.toml", found)]
		.map(|(name, text)| write(dir.join(name), &text));
	// The exit status, standard output, and standard error of one run.
	let run = |config: &Path, args: &[&str]| {
		let out = vibez()
			.arg("--config")
			.arg(config)
			.args(args)
			.output()
			.unwrap();
		let text = |bytes| String::from_utf8(bytes).unwrap();
		(out.status.code(), text(out.stdout), text(out.stderr))
	};
	let line = |path: &Path| format!("{}\n", path.display());
	let z_ = z.to_str().unwrap();

	// With no library folder the entry names no file, so the list is locked.
	// `--add` exits with status 1 and the reason, and writes nothing.
	assert_eq!(
		run(&bare, &["--add", "mix", z_]),
		(
			Some(1),
			String::new(),
			"vibez: mix: locked, a relative entry names no file\n".into()
		)
	);
	assert_eq!(fs::read_to_string(&mix).unwrap(), "far.mp3\n");
	// `--show` still prints the path vibez would play, which is the one
	// beside the playlist.
	assert_eq!(
		run(&bare, &["--show", "mix"]),
		(Some(0), line(&lists.join("far.mp3")), String::new())
	);

	// With the library folder named, the entry is found under it. `--show`
	// prints that path, and `--add` lands and writes it as an absolute line.
	assert_eq!(
		run(&found, &["--show", "mix"]),
		(Some(0), line(&far), String::new())
	);
	assert_eq!(
		run(&found, &["--add", "mix", z_]),
		(Some(0), String::new(), String::new())
	);
	assert_eq!(fs::read_to_string(&mix).unwrap(), line(&far) + &line(&z));

	// A playlist file given as a PATH is locked the same way. Its one entry
	// names no file beside it or under the library folder. `--new` and `--add`
	// refuse the whole run with the file's name, though `z` came first: no
	// list is made, and `mix` keeps its bytes.
	let fav = write(dir.join("mpd").join("fav.m3u"), "artist/song.mp3\n");
	let fav_ = fav.to_str().unwrap();
	for args in [["--new", "fresh", z_, fav_], ["--add", "mix", z_, fav_]] {
		assert_eq!(
			run(&found, &args),
			(
				Some(1),
				String::new(),
				"vibez: fav.m3u: locked, a relative entry names no file\n".into()
			)
		);
	}
	assert!(!lists.join("fresh.m3u8").exists());
	assert_eq!(fs::read_to_string(&mix).unwrap(), line(&far) + &line(&z));

	// `--new` with no PATH makes an empty list, and never takes the library
	// folder's files.
	assert_eq!(
		run(&found, &["--new", "empty"]),
		(Some(0), String::new(), String::new())
	);
	assert_eq!(fs::read_to_string(lists.join("empty.m3u8")).unwrap(), "");
}

#[test]
fn home_paths() {
	// The path takes the form vibez writes one in, and that form folds a
	// `//` in the target folder's path.
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("home_paths");
	let _ = fs::remove_dir_all(&dir);
	// Every child gets this home folder and this working folder. A `~` that
	// nothing expands would name a folder under the working folder.
	let (home, cwd) = (dir.join("home"), dir.join("cwd"));
	fs::create_dir_all(&cwd).unwrap();
	let lists = home.join("lists");
	// The playlist holds one relative entry, with no file beside it. A file of
	// that name is in the home folder's `Music`, and another is in a folder
	// outside the home folder.
	write(lists.join("mix.m3u8"), "far.mp3\n");
	let audio = dir.join("audio");
	let far = write(home.join("Music").join("far.mp3"), "");
	let other = write(audio.join("far.mp3"), "");
	// Each settings file writes the playlist folder with a `~`. The first has
	// no `path` key, and it sits in the home folder for the `--config` run.
	let playlists = "[library]\nplaylists = \"~/lists\"\n";
	let config = |name: &str, path: &str| write(dir.join(name), &format!("{playlists}{path}"));
	let unset = write(home.join("settings.toml"), playlists);
	let tilde = config("tilde.toml", "path = \"~/Music\"\n");
	let set = config("set.toml", &format!("path = '{}'\n", audio.display()));
	let nope = config("nope.toml", "path = \"~/nope\"\n");

	let child = || {
		let mut cmd = vibez();
		cmd.current_dir(&cwd)
			.env("HOME", &home)
			.env("USERPROFILE", &home);
		cmd
	};
	// Standard output of a run that works and prints nothing to standard
	// error.
	let run = |config: &Path, args: &[&str]| {
		let out = child()
			.arg("--config")
			.arg(config)
			.args(args)
			.output()
			.unwrap();
		let text = |bytes| String::from_utf8(bytes).unwrap();
		assert_eq!(
			(out.status.code(), &*text(out.stderr)),
			(Some(0), ""),
			"{args:?}"
		);
		text(out.stdout)
	};
	let line = |path: &Path| format!("{}\n", path.display());

	// `playlists = "~/lists"` is the home folder's `lists`, so `--list` prints
	// the playlist there and `--new` writes its file there.
	assert_eq!(run(&unset, &["--list"]), "mix\n");
	assert_eq!(run(&unset, &["--new", "fresh"]), "");
	assert_eq!(fs::read_to_string(lists.join("fresh.m3u8")).unwrap(), "");

	// `path = "~/Music"` is the home folder's `Music`, so the entry is found
	// under it.
	assert_eq!(run(&tilde, &["--show", "mix"]), line(&far));
	// With no `path` key, that folder is the default library.
	assert_eq!(run(&unset, &["--show", "mix"]), line(&far));
	// A written `path` wins over the default, though the home folder's
	// `Music` still holds its own file.
	assert_eq!(run(&set, &["--show", "mix"]), line(&other));
	assert!(far.is_file());

	// `--config=~/settings.toml` reads the file of that name in the home
	// folder. No shell is between the test and the binary, so the `~` reaches
	// vibez as written.
	let out = child()
		.args(["--config=~/settings.toml", "--list"])
		.output()
		.unwrap();
	assert!(out.status.success() && out.stderr.is_empty());
	assert_eq!(String::from_utf8(out.stdout).unwrap(), "fresh\nmix\n");

	// A written `path` that names no folder is still an error before the
	// terminal is taken, and the error names the path under the home folder.
	fails(child().arg("--config").arg(&nope), &home.join("nope"), &[]);

	// No run made a folder named `~`.
	assert!(!cwd.join("~").exists());
}

#[test]
fn written_library() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("written_library");
	let _ = fs::remove_dir_all(&dir);
	let home = dir.join("home");
	let music = home.join("Music");
	fs::create_dir_all(&music).unwrap();
	// A run with no PATH and no playlist, under a settings file that writes
	// `path`, so the queue would come from that path. It gives the exit
	// status and both outputs.
	let run = |path: &Path| {
		let text = format!("[library]\npath = '{}'\n", path.display());
		let out = vibez()
			.env("HOME", &home)
			.env("USERPROFILE", &home)
			.arg("--config")
			.arg(write(dir.join("settings.toml"), &text))
			.output()
			.unwrap();
		let err = String::from_utf8(out.stderr).unwrap();
		(out.status.code(), err, out.stdout)
	};
	// The run exits 1 with one line on standard error and nothing on
	// standard output, so the terminal was never touched.
	let refused = |path: &Path, why: &str| {
		let line = format!("vibez: {}: {why}\n", path.display());
		(Some(1), line, vec![])
	};

	// A library is a folder, so a `path` that names a track or a playlist
	// file is an error, and neither is queued as a PATH would be.
	let track = write(dir.join("one.mp3"), "");
	let list = write(dir.join("list.m3u8"), "one.mp3\n");
	for file in [&track, &list] {
		assert_eq!(run(file), refused(file, "not a folder"));
	}

	// The home folder's `Music` can't be read. Left unset it would be the
	// default library, and vibez would start with nothing queued. Written, it
	// is an error with the system's reason. File modes are Unix's, and root
	// reads past them, so this part needs Unix and a user who isn't root.
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		let mode = |mode| fs::set_permissions(&music, fs::Permissions::from_mode(mode)).unwrap();
		mode(0o000);
		let ran = fs::read_dir(&music)
			.err()
			.map(|denied| (run(&music), denied));
		// The mode goes back before anything can fail, so the next run can
		// clear the folder.
		mode(0o755);
		if let Some((ran, denied)) = ran {
			assert_eq!(ran, refused(&music, &denied.to_string()));
		}
	}
}

#[test]
fn relative_playlist_error() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("relative_playlist_error");
	let _ = fs::remove_dir_all(&dir);
	// The playlist isn't UTF-8, so it can't be read.
	fs::create_dir_all(dir.join("rel")).unwrap();
	fs::write(dir.join("rel").join("latin.m3u"), b"caf\xe9.mp3\n").unwrap();

	// The run starts in the folder above the playlist's, and names the
	// playlist by a relative path. The error names that path as it was given,
	// and not the absolute path vibez makes of it.
	let out = vibez()
		.current_dir(&dir)
		.arg("rel/latin.m3u")
		.output()
		.unwrap();
	let err = String::from_utf8(out.stderr).unwrap();
	assert_eq!(out.status.code(), Some(1));
	assert!(out.stdout.is_empty());
	assert!(err.starts_with("vibez: rel/latin.m3u: "), "{err}");
	assert!(!err.contains(&dir.display().to_string()), "{err}");
}

// File modes are Unix's, and root reads past them, so this test needs Unix
// and does nothing for root.
#[cfg(unix)]
#[test]
fn relative_folder_error() {
	use std::os::unix::fs::PermissionsExt;
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("relative_folder_error");
	let _ = fs::remove_dir_all(&dir);
	let shut = dir.join("rel").join("shut");
	fs::create_dir_all(&shut).unwrap();
	let lists = dir.join("lists");
	let config = write(
		dir.join("settings.toml"),
		&format!("[library]\nplaylists = '{}'\n", lists.display()),
	);
	// The run starts in the folder two above the one that can't be read. It
	// gives the exit status and both outputs.
	let run = |args: &[&str]| {
		let out = vibez()
			.current_dir(&dir)
			.arg("--config")
			.arg(&config)
			.args(args)
			.output()
			.unwrap();
		let err = String::from_utf8(out.stderr).unwrap();
		(out.status.code(), err, out.stdout)
	};

	let mode = |mode| fs::set_permissions(&shut, fs::Permissions::from_mode(mode)).unwrap();
	mode(0o000);
	let ran = fs::read_dir(&shut)
		.err()
		.map(|denied| (run(&["rel/shut"]), run(&["--new", "x", "rel/shut"]), denied));
	// The mode goes back before anything can fail, so the next run can clear
	// the folder.
	mode(0o755);
	// The error names the folder by the relative path it was given, and not
	// by the absolute path vibez makes of it. The reason is the system's.
	if let Some((queued, new, denied)) = ran {
		let refused = (Some(1), format!("vibez: rel/shut: {denied}\n"), vec![]);
		assert_eq!(queued, refused);
		assert_eq!(new, refused);
	}
	assert!(!lists.exists());
}
