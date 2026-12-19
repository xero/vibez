//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use crossterm::event::KeyEvent;
use ratatui::{buffer::Buffer, layout::Rect, text::Line, widgets::Widget};

use crate::{
	app::{Action, Browse, Shared},
	config::Settings,
};

/// One pane's cursor and scroll on this screen. The placeholder has nothing
/// to keep yet.
#[derive(Default)]
pub struct State;

impl State {
	pub fn typing(&self) -> bool {
		false
	}
}

pub fn key(_state: &mut State, _shared: &Shared, _key: KeyEvent) -> Vec<Action> {
	Vec::new()
}

pub fn browse(_state: &mut State, _shared: &Shared, _key: Browse) -> Vec<Action> {
	Vec::new()
}

pub fn changed(_state: &mut State, _shared: &Shared, _asked: bool) {}

pub fn draw(_state: &State, _shared: &Shared, _cfg: &Settings, area: Rect, buf: &mut Buffer) {
	Line::from("playlist browser").render(area, buf);
}
