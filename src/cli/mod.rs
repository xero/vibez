//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::path::PathBuf;

use clap::{Arg, ArgAction, Command, value_parser};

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

pub struct Args {
	pub config: Option<PathBuf>,
	/// The files and folders to play, in the order given.
	pub paths: Vec<PathBuf>,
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

Each PATH is a file or a folder of files to play.

Options:
  -c, --config=FILE  read settings from FILE
  -h, --help         display this help and exit
  -V, --version      output version information and exit

Report bugs to: https://github.com/xero/vibez/security/advisories
vibez home page: <https://github.com/xero/vibez>

{}
",
		license!()
	)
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
	Args {
		config: found.remove_one("config"),
		paths: found.remove_many("paths").into_iter().flatten().collect(),
	}
}
