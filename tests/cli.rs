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

/// The built binary, cut off from the settings of whoever runs the suite.
fn vibez() -> Command {
	let mut cmd = Command::new(BIN);
	cmd.stdin(Stdio::null())
		.env_remove("XDG_CONFIG_HOME")
		.env_remove("HOME")
		.env_remove("APPDATA");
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
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli");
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

Each PATH is a file or a folder of files to play.

Options:
  -c, --config=FILE  read settings from FILE
  -h, --help         display this help and exit
  -V, --version      output version information and exit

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
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("paths");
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
			"Each PATH is a file or a folder of files to play.",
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
