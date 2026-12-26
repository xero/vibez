//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::process::ExitCode;

use anyhow::Context;
use vibez::{app, cli, config, model};

fn run() -> anyhow::Result<()> {
	let args = cli::parse();
	// The config loads first, so a bad file exits before the terminal is taken.
	let settings = config::load(args.config.as_deref())?;
	let dir = || {
		let dir = settings.library.playlist_dir();
		dir.context("no home folder for the playlists, so set [library] playlists")
	};
	let library = settings.library.path.as_deref();
	// A playlist operation prints and exits. It takes neither the terminal
	// nor the sound device.
	if let Some(op) = args.op {
		return cli::run(op, &args.paths, &dir()?, library);
	}
	// A path or a playlist that can't be read exits here too.
	let dir = args.playlist.is_some().then(dir).transpose()?;
	let playlist = dir.as_deref().zip(args.playlist.as_deref());
	let defaulted = settings.library.defaulted;
	let (queue, library, fault) = model::pick(&args.paths, playlist, library, defaulted)?;
	app::run(settings, queue, library, fault)
}

fn main() -> ExitCode {
	match run() {
		Ok(()) => ExitCode::SUCCESS,
		Err(e) => {
			eprintln!("vibez: {e:#}");
			ExitCode::FAILURE
		}
	}
}
