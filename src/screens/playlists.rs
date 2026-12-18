//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use crossterm::event::KeyEvent;

use crate::app::{Action, Shared};

/// One pane's cursor and scroll on this screen. The placeholder has nothing
/// to keep yet.
#[derive(Default)]
pub struct State;

pub fn key(_state: &mut State, _shared: &Shared, _key: KeyEvent) -> Vec<Action> {
	Vec::new()
}
