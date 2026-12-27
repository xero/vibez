//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{borrow::Cow, path::Path};

use ratatui::text::Span;

use crate::config::Settings;

pub(super) fn file_name(path: &Path) -> Cow<'_, str> {
	path.file_name()
		.unwrap_or(path.as_os_str())
		.to_string_lossy()
}

// Text is measured and cut in terminal cells, so a wide character counts as
// the two cells it takes.
pub(super) fn width(text: &str) -> usize {
	Span::raw(text).width()
}

// A text too wide for `max` cells is cut, and ends in the ellipsis. Cells too
// few for the ellipsis hold nothing, so a cut never draws past its cells.
pub(super) fn cut(text: &str, max: usize, cfg: &Settings) -> String {
	if width(text) <= max {
		return text.into();
	}
	let ellipsis = &cfg.symbols.ellipsis;
	let Some(mut room) = max.checked_sub(width(ellipsis)) else {
		return String::new();
	};
	let mut kept = String::new();
	for c in text.chars() {
		let cells = width(c.encode_utf8(&mut [0; 4]));
		if cells > room {
			break;
		}
		room -= cells;
		kept.push(c);
	}
	kept + ellipsis
}

// Where the window starts, given where it started in the last frame. The
// cursor moves freely inside the window, and the window moves only when the
// cursor comes within `margin` rows of an edge. A margin wider than half the
// window would have the two edges fight, so it is cut to that.
pub(super) fn window(
	offset: usize,
	cursor: usize,
	room: usize,
	total: usize,
	margin: usize,
) -> usize {
	if room == 0 || total <= room {
		return 0;
	}
	let margin = margin.min((room - 1) / 2);
	offset
		.min(cursor.saturating_sub(margin))
		.max((cursor + margin + 1).saturating_sub(room))
		.min(total - room)
}
