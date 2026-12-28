//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

mod album_art;
mod input;
mod list;
mod metadata;
mod now_playing;
mod playlists;
mod synesthesia;

use crossterm::event::KeyEvent;
use ratatui::{buffer::Buffer, layout::Rect};

pub use input::typed;

use crate::{
	app::{Action, Browse, Shared, Tag},
	art::Style,
	config::Settings,
	synesthesia::{Mode, Orientation},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Screen {
	#[default]
	NowPlaying,
	Metadata,
	Playlists,
	Synesthesia,
	AlbumArt,
}

impl Screen {
	/// The order the screens cycle in.
	const ALL: [Screen; 5] = [
		Screen::NowPlaying,
		Screen::Metadata,
		Screen::Playlists,
		Screen::Synesthesia,
		Screen::AlbumArt,
	];

	/// The next screen, or the previous one, wrapping at both ends.
	pub fn step(self, forward: bool) -> Self {
		let n = Self::ALL.len();
		let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
		Self::ALL[(at + if forward { 1 } else { n - 1 }) % n]
	}
}

/// What one pane shows. It holds the pane's own state for every screen, so
/// two panes on one screen keep separate cursors, and a pane gets its place
/// back when it returns to a screen.
#[derive(Default)]
pub struct View {
	pub screen: Screen,
	now_playing: now_playing::State,
	metadata: metadata::State,
	playlists: playlists::State,
	synesthesia: synesthesia::State,
	album_art: album_art::State,
}

impl View {
	pub fn new(screen: Screen) -> Self {
		Self {
			screen,
			..Self::default()
		}
	}

	/// Hands a key to the screen this pane shows. The screen changes only
	/// its own state and asks for the rest through actions.
	pub fn key(&mut self, shared: &Shared, key: KeyEvent) -> Vec<Action> {
		match self.screen {
			Screen::NowPlaying => now_playing::key(&mut self.now_playing, shared, key),
			Screen::Metadata => metadata::key(&mut self.metadata, shared, key),
			Screen::Playlists => playlists::key(&mut self.playlists, shared, key),
			Screen::Synesthesia => synesthesia::key(&mut self.synesthesia, shared, key),
			Screen::AlbumArt => album_art::key(&mut self.album_art, shared, key),
		}
	}

	/// Hands a paste to the text input the screen this pane shows has open.
	/// The text is made one line first, here, so every input takes a paste
	/// by one rule. A screen with no input open drops it.
	pub fn paste(&mut self, shared: &Shared, text: &str) {
		let text = input::pasted(text);
		match self.screen {
			Screen::Metadata => metadata::paste(&mut self.metadata, &text),
			Screen::Playlists => playlists::paste(&mut self.playlists, shared, &text),
			_ => {}
		}
	}

	/// Hands a browser key to this pane's playlist browser.
	pub fn browse(&mut self, shared: &Shared, key: Browse) -> Vec<Action> {
		playlists::browse(&mut self.playlists, shared, key)
	}

	/// Hands a tag screen key to this pane's tag screen.
	pub fn tag(&mut self, shared: &Shared, key: Tag) -> Vec<Action> {
		metadata::tag(&mut self.metadata, shared, key)
	}

	/// Steps the screen this pane shows to the next style, or to the one
	/// before, and returns the style it lands on. Album art and Synesthesia
	/// each keep a style of their own, so a step on one leaves the other's
	/// alone. Any other screen has none.
	pub fn restyle(&mut self, cfg: &Settings, forward: bool) -> Option<Style> {
		match self.screen {
			Screen::AlbumArt => Some(album_art::restyle(&mut self.album_art, cfg, forward)),
			Screen::Synesthesia => Some(synesthesia::restyle(&mut self.synesthesia, cfg, forward)),
			_ => None,
		}
	}

	/// Steps this pane's Synesthesia to the next mode, or to the one before,
	/// and returns the mode it lands on.
	pub fn remode(&mut self, cfg: &Settings, forward: bool) -> Mode {
		synesthesia::remode(&mut self.synesthesia, cfg, forward)
	}

	/// Turns this pane's goniometer the other way, and returns the way it
	/// lands on.
	pub fn flip(&mut self, cfg: &Settings) -> Orientation {
		synesthesia::flip(&mut self.synesthesia, cfg)
	}

	/// Whether the screen this pane shows is taking typed text.
	pub fn typing(&self) -> bool {
		match self.screen {
			Screen::Playlists => self.playlists.typing(),
			Screen::Metadata => self.metadata.typing(),
			_ => false,
		}
	}

	/// Whether `key` types a character into the text this pane's screen is
	/// taking.
	pub fn types(&self, key: KeyEvent) -> bool {
		self.typing() && input::typed(key).is_some()
	}

	/// Tells this pane's tag screen that the save it asked for landed.
	pub fn saved(&mut self) {
		metadata::saved(&mut self.metadata);
	}

	/// Tells this pane's browser that a playlist changed, or that `app` read
	/// one again. `asked` marks the pane that asked for a change. A pane
	/// showing another screen is told too, because it gets its place back
	/// when it returns to the browser.
	pub fn changed(&mut self, shared: &Shared, asked: bool) {
		playlists::changed(&mut self.playlists, shared, asked);
	}

	/// Tells this pane's browser that `app` refused an add because the
	/// playlist `from` has lost the track, and read that playlist again.
	/// Every pane is told, as it is of a change.
	pub fn lost(&mut self, shared: &Shared, from: &str) {
		playlists::lost(&mut self.playlists, shared, from);
	}

	/// Draws the screen this pane shows inside `area`.
	pub fn draw(&self, shared: &Shared, cfg: &Settings, area: Rect, buf: &mut Buffer) {
		match self.screen {
			Screen::NowPlaying => now_playing::draw(&self.now_playing, shared, cfg, area, buf),
			Screen::Metadata => metadata::draw(&self.metadata, shared, cfg, area, buf),
			Screen::Playlists => playlists::draw(&self.playlists, shared, cfg, area, buf),
			Screen::Synesthesia => synesthesia::draw(&self.synesthesia, shared, cfg, area, buf),
			Screen::AlbumArt => album_art::draw(&self.album_art, shared, cfg, area, buf),
		}
	}
}
