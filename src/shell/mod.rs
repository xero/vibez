//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

mod draw;
mod panes;

use std::time::{Duration, Instant};

use crossterm::event::KeyEvent;

pub use draw::draw;
pub use panes::{Dir, Pane, Panes, Split};

use crate::{
	app::Action,
	config::{Keymap, Settings},
	screens::{Screen, View},
};

/// The four modes the user sees. A mode holds until Esc.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mode {
	#[default]
	Normal,
	Focus,
	Resize,
	Move,
}

/// The keymap table a key is looked up in. The leader is one more table and
/// not a fifth mode, so the mode it was pressed in stays where it is. Each
/// screen has a table for its own keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lookup {
	Mode(Mode),
	Leader,
	Screen(Screen),
}

pub struct Shell {
	pub panes: Panes<View>,
	mode: Mode,
	leader: bool,
	/// When the mode was set. The border animation counts its steps from here.
	entered: Option<Instant>,
	/// The alert's text, and when it ends.
	alert: Option<(String, Instant)>,
}

impl Default for Shell {
	fn default() -> Self {
		Self {
			panes: Panes::new(View::default()),
			mode: Mode::default(),
			leader: false,
			entered: None,
			alert: None,
		}
	}
}

impl Shell {
	pub fn mode(&self) -> Mode {
		self.mode
	}

	/// The table the next key is looked up in.
	pub fn table(&self) -> Lookup {
		if self.leader {
			Lookup::Leader
		} else {
			Lookup::Mode(self.mode)
		}
	}

	/// Turns a key into its action. The leader covers one key, so any lookup
	/// ends it, bound or not. In normal mode a key with no row of its own is
	/// looked up in the table of the focused pane's screen. A screen that is
	/// taking typed text has that table skipped, so the key reaches it as
	/// text.
	pub fn lookup(&mut self, keymap: &Keymap, key: KeyEvent) -> Option<Action> {
		let table = self.table();
		self.leader = false;
		keymap.get(table, key).or_else(|| {
			let view = self.panes.focused()?;
			(table == Lookup::Mode(Mode::Normal) && !view.typing())
				.then(|| keymap.get(Lookup::Screen(view.screen), key))
				.flatten()
		})
	}

	/// Whether a key that `lookup` gives no action goes to the focused
	/// pane's screen. In normal mode every such key does. The key after the
	/// leader doesn't, with one exception: the leader itself, while that
	/// screen takes typed text. So the leader pressed twice reaches the open
	/// input as one press of its key. `lookup` ends the leader, so this is
	/// asked first.
	pub fn passes(&self, keymap: &Keymap, key: KeyEvent) -> bool {
		let twice = || {
			keymap.get(Lookup::Mode(self.mode), key) == Some(Action::Leader)
				&& self.panes.focused().is_some_and(View::typing)
		};
		self.mode == Mode::Normal && (!self.leader || twice())
	}

	/// Sends the next key to the leader's table.
	pub fn lead(&mut self) {
		self.leader = true;
	}

	/// Sets the mode and starts its alert. Normal mode has one only when
	/// the settings ask for it, and without one it takes down the alert
	/// that is up.
	pub fn set_mode(&mut self, mode: Mode, cfg: &Settings, now: Instant) {
		self.mode = mode;
		self.entered = Some(now);
		if mode != Mode::Normal || cfg.alert.show_normal {
			let text = match mode {
				Mode::Normal => "normal mode",
				Mode::Focus => "focus mode",
				Mode::Resize => "resize mode",
				Mode::Move => "move mode",
			};
			self.flash(text, cfg.alert.duration_ms, now);
		} else {
			self.alert = None;
		}
	}

	/// Shows `text` in the alert for `ms`, in place of the alert that is up.
	/// There is no queue. An alert of zero length never shows, so it
	/// replaces nothing. A control character, which a file's name can hold,
	/// has no glyph and throws the box's width off, so each one becomes a
	/// space.
	pub fn flash(&mut self, text: &str, ms: u32, now: Instant) {
		if ms > 0 {
			let text = text.replace(char::is_control, " ");
			self.alert = now
				.checked_add(Duration::from_millis(ms.into()))
				.map(|end| (text, end));
		}
	}

	/// How many steps the border animation has taken, or `None` when it is
	/// still.
	fn step(&self, cfg: &Settings, now: Instant) -> Option<u64> {
		if self.mode == Mode::Normal || !cfg.animation.enabled {
			return None;
		}
		let run = now.saturating_duration_since(self.entered?).as_millis();
		Some((run / u128::from(cfg.animation.interval_ms.get())) as u64)
	}

	/// When the frame next changes with no key pressed: the alert's end or
	/// the next animation step. `None` means nothing is pending.
	pub fn deadline(&self, cfg: &Settings, now: Instant) -> Option<Instant> {
		let alert = self.alert.as_ref().map(|a| a.1).filter(|end| *end > now);
		let step = self.step(cfg, now).and_then(|n| {
			let ms = u64::from(cfg.animation.interval_ms.get()).saturating_mul(n + 1);
			self.entered?.checked_add(Duration::from_millis(ms))
		});
		alert.into_iter().chain(step).min()
	}
}
