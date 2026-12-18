//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::process::ExitCode;

use vibez::{cli, config};

fn run() -> anyhow::Result<()> {
	let args = cli::parse();
	// The config loads first, so a bad file exits before the terminal is taken.
	let _settings = config::load(args.config.as_deref())?;
	Ok(())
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
