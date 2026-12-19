//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::time::Instant;

use ratatui::{
	Frame,
	buffer::Buffer,
	layout::Rect,
	style::{Color, Style},
	symbols::merge::MergeStrategy,
	text::Line,
	widgets::{Block, Clear, Padding, Widget},
};

use super::Shell;
use crate::{app::Shared, config::Settings};

const TOO_SMALL: &str = "terminal too small";

// `x` marks a dash. The spacing is xero's first animation frame.
const DASHES: &[u8] = b"x-----x----x--";

/// Draws one frame: the panes first, then the alert over them.
pub fn draw(shell: &mut Shell, shared: &Shared, cfg: &Settings, frame: &mut Frame, now: Instant) {
	let area = frame.area();
	shell.panes.fit(area);
	let buf = frame.buffer_mut();
	let Some(panes) = shell.panes.panes() else {
		let row = Rect::new(
			area.x,
			area.y + area.height / 2,
			area.width,
			area.height.min(1),
		);
		Line::from(TOO_SMALL).centered().render(row, buf);
		return;
	};

	let mut focused = None;
	for pane in &panes {
		// Neighbours overlap by one cell, and merging turns the doubled line
		// into one line with its joins.
		let block = Block::bordered()
			.border_style(Style::new().fg(cfg.colors.border))
			.merge_borders(MergeStrategy::Exact)
			.padding(Padding::uniform(cfg.pane.padding));
		let inner = block.inner(pane.rect);
		block.render(pane.rect, buf);
		pane.item.draw(shared, cfg, inner, buf);
		if pane.focused {
			focused = Some(pane.rect);
		}
	}
	if let Some(rect) = focused {
		tint(buf, rect, cfg.colors.border_focus);
		if let Some(step) = shell.step(cfg, now) {
			march(buf, rect, step);
		}
	}
	if let Some((text, _)) = shell.alert.as_ref().filter(|a| a.1 > now) {
		alert(buf, area, text, cfg);
	}
}

fn on_edge(r: Rect, x: u16, y: u16) -> bool {
	x == r.x || x == r.right() - 1 || y == r.y || y == r.bottom() - 1
}

// Colors every border cell of the focused pane, shared lines included.
fn tint(buf: &mut Buffer, r: Rect, color: Color) {
	for p in r.positions().filter(|p| on_edge(r, p.x, p.y)) {
		buf[p].set_fg(color);
	}
}

// The dashes replace only plain line cells on the top and bottom edges, so
// corners and joins stay whole. ratatui can't merge a dashed line with a
// solid one, which is why this runs after the borders.
fn march(buf: &mut Buffer, r: Rect, step: u64) {
	let len = DASHES.len();
	let shift = (step % len as u64) as usize;
	for y in [r.y, r.bottom() - 1] {
		for i in 1..r.width.saturating_sub(1) {
			let cell = &mut buf[(r.x + i, y)];
			if DASHES[(usize::from(i) - 1 + len - shift) % len] == b'x' && cell.symbol() == "─" {
				cell.set_symbol("┄");
			}
		}
	}
}

fn alert(buf: &mut Buffer, area: Rect, text: &str, cfg: &Settings) {
	let colors = Style::new().fg(cfg.colors.alert_fg).bg(cfg.colors.alert_bg);
	// One blank cell pads the text on each side.
	let line = Line::styled(format!(" {text} "), colors);
	// The box never outgrows the frame, and a line too long for it is cut at
	// the right. A line's width is in cells, and a file's name can fill
	// fewer cells than it has bytes.
	let width = line.width().saturating_add(2).min(area.width.into()) as u16;
	if width < 2 || area.height < 3 {
		return;
	}
	// The box sits in the bottom-right corner, with its right and bottom
	// lines on the frame's own.
	let r = Rect::new(area.right() - width, area.bottom() - 3, width, 3);
	// A frame cell under the box keeps its color. Only its glyph changes.
	let kept: Vec<_> = r
		.positions()
		.filter(|p| on_edge(area, p.x, p.y))
		.map(|p| (p, buf[p].style()))
		.collect();
	// Merging the box into the borders under it leaves stray joins where a
	// pane line runs beneath it. So the box is cleared and drawn plain, and
	// `heal` rejoins only the lines that end at its edge.
	Clear.render(r, buf);
	Block::bordered()
		.border_style(Style::new().fg(cfg.colors.border))
		.render(r, buf);
	heal(buf, r, area);
	for (p, style) in kept {
		buf[p].set_style(style);
	}
	line.render(Rect::new(r.x + 1, r.y + 1, width - 2, 1), buf);
}

// Gives each cell on the box's edge a stub toward any outside neighbour
// whose glyph has a stroke pointing at it.
fn heal(buf: &mut Buffer, r: Rect, area: Rect) {
	const DOWN: &str = "│┌┐├┤┬┼";
	const UP: &str = "│└┘├┤┴┼";
	const RIGHT: &str = "─┄┌└├┬┴┼";
	const LEFT: &str = "─┄┐┘┤┬┴┼";
	// An empty symbol is a substring of everything, so it never counts.
	let points = |buf: &Buffer, x: u16, y: u16, set: &str| {
		let symbol = buf[(x, y)].symbol();
		!symbol.is_empty() && set.contains(symbol)
	};
	for p in r.positions().filter(|p| on_edge(r, p.x, p.y)) {
		let (x, y) = (p.x, p.y);
		let mut stubs = vec![];
		if y == r.y && y > area.y && points(buf, x, y - 1, DOWN) {
			stubs.push("╵");
		}
		if y == r.bottom() - 1 && y + 1 < area.bottom() && points(buf, x, y + 1, UP) {
			stubs.push("╷");
		}
		if x == r.x && x > area.x && points(buf, x - 1, y, RIGHT) {
			stubs.push("╴");
		}
		if x == r.right() - 1 && x + 1 < area.right() && points(buf, x + 1, y, LEFT) {
			stubs.push("╶");
		}
		for stub in stubs {
			buf[p].merge_symbol(stub, MergeStrategy::Exact);
		}
	}
}
