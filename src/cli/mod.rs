//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	fmt::Display,
	io::{self, Write},
	path::{Path, PathBuf},
};

use anyhow::Result;
use clap::{Arg, ArgAction, ArgGroup, Command, value_parser};

use crate::model::{self, playlist::Store};

// AGENTS.md, Authoritative Sources: this line replaces the copyright and
// license lines of GNU Coding Standards §4.8.1, --version. A macro holds it
// because `concat!` takes only literals.
macro_rules! license {
	() => {
		"Licensed MIT . MMXXVI . xero harrison . https://x-e.ro"
	};
}

// §4.8.1 wants the name as a constant and the version after the last space
// of the first line. clap prints the command's name before this text.
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "\n", license!());

/// A playlist operation that runs without the TUI. Each one but `List`
/// holds the playlist's name.
pub enum Op {
	List,
	Show(String),
	New(String),
	Add(String),
	Delete(String),
}

pub struct Args {
	pub config: Option<PathBuf>,
	/// The files and folders to play or to put in a playlist, in the order
	/// given.
	pub paths: Vec<PathBuf>,
	/// The operation to run in place of the TUI.
	pub op: Option<Op>,
	/// The playlist the TUI starts with as its queue.
	pub playlist: Option<String>,
}

// help2man manual, chapter 3, --help Recommendations. The synopsis holds
// argv[0] with no directory stripping, and help2man reads the rows under
// "Options:" as the OPTIONS section. clap can't print a bare --config=FILE
// row, so the text is written by hand and clap only parses.
fn help(argv0: &str) -> String {
	format!(
		"\
Usage: {argv0} [OPTION]... [PATH]...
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

{}
",
		license!()
	)
}

// A playlist flag that takes the playlist's name.
fn named(id: &'static str, short: char) -> Arg {
	Arg::new(id).short(short).long(id).value_name("NAME")
}

pub fn command(argv0: &str) -> Command {
	Command::new("vibez")
		.version(VERSION)
		.override_usage(format!("{argv0} [OPTION]... [PATH]..."))
		.override_help(help(argv0))
		.disable_help_flag(true)
		.disable_version_flag(true)
		.arg(
			Arg::new("config")
				.short('c')
				.long("config")
				.value_name("FILE")
				.value_parser(value_parser!(PathBuf)),
		)
		.arg(
			Arg::new("list")
				.short('l')
				.long("list")
				.action(ArgAction::SetTrue)
				.conflicts_with("paths"),
		)
		.arg(named("show", 's').conflicts_with("paths"))
		.arg(named("new", 'n'))
		.arg(named("add", 'a').requires("paths"))
		.arg(named("delete", 'd').conflicts_with("paths"))
		.arg(named("playlist", 'p').conflicts_with("paths"))
		// One playlist flag to a run. A second one is a usage error.
		.group(
			ArgGroup::new("playlists").args(["list", "show", "new", "add", "delete", "playlist"]),
		)
		.arg(
			Arg::new("help")
				.short('h')
				.long("help")
				.action(ArgAction::Help),
		)
		.arg(
			Arg::new("version")
				.short('V')
				.long("version")
				.action(ArgAction::Version),
		)
		.arg(
			Arg::new("paths")
				.value_name("PATH")
				.action(ArgAction::Append)
				.value_parser(value_parser!(PathBuf)),
		)
}

pub fn parse() -> Args {
	let argv0 = std::env::args_os().next().unwrap_or_default();
	let mut found = command(&argv0.to_string_lossy()).get_matches();
	let op = found
		.remove_one("show")
		.map(Op::Show)
		.or_else(|| found.remove_one("new").map(Op::New))
		.or_else(|| found.remove_one("add").map(Op::Add))
		.or_else(|| found.remove_one("delete").map(Op::Delete))
		.or_else(|| found.get_flag("list").then_some(Op::List));
	Args {
		config: found.remove_one("config"),
		paths: found.remove_many("paths").into_iter().flatten().collect(),
		op,
		playlist: found.remove_one("playlist"),
	}
}

// Prints each item on a line of its own. `println!` panics when the reader of
// a pipe has gone, and this doesn't. A reader that closes the pipe early, as
// `head` does, has all it wanted, so the rest is dropped and that is no error.
fn print(lines: impl IntoIterator<Item: Display>) -> io::Result<()> {
	let mut out = io::stdout().lock();
	for line in lines {
		match writeln!(out, "{line}") {
			Err(e) if e.kind() == io::ErrorKind::BrokenPipe => break,
			wrote => wrote?,
		}
	}
	Ok(())
}

/// Runs `op` on the playlists in the folder `dir`, and prints what it asks
/// for. `--new` and `--add` take each PATH the way the queue does, so a
/// folder gives the audio files under it. A playlist file that is locked is
/// refused, and then nothing is written. Both report a fault of the playlist
/// they name before a fault of a PATH. `library` is the `[library]` folder,
/// where a relative entry of a playlist is looked for second, as it is in the
/// TUI.
pub fn run(op: Op, paths: &[PathBuf], dir: &Path, library: Option<&Path>) -> Result<()> {
	let store = Store::new(dir).library(library);
	// With no PATH the queue would be the library's files, and `--new` with
	// no PATH makes an empty list.
	let given = || match paths {
		[] => Ok(vec![]),
		_ => model::unlocked(paths, library),
	};
	match op {
		Op::List => print(store.names()?)?,
		Op::Show(name) => print(store.read(&name)?.iter().map(|path| path.display()))?,
		// The name is checked before a PATH is read, so a PATH's fault never
		// hides the name's, and no folder is searched for a list that can't
		// be written. `create` and `add` check again when they write.
		Op::New(name) => {
			store.vacant(&name)?;
			store.create(&name, &given()?)?
		}
		Op::Add(name) => {
			store.unlocked(&name)?;
			store.add(&name, &given()?)?
		}
		Op::Delete(name) => store.delete(&name)?,
	}
	Ok(())
}
