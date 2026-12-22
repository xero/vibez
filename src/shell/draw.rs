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
	layout::{Position, Rect},
	style::{Color, Style},
	text::Line,
	widgets::{Block, Clear, Padding, Widget},
};

use super::{Mode, Shell};
use crate::{
	app::Shared,
	config::{Border, Settings},
};

const TOO_SMALL: &str = "terminal too small";

// `x` marks a dash. The spacing is xero's first animation frame.
const DASHES: &[u8] = b"x-----x----x--";

// The directions a border line leaves a cell in.
const UP: u8 = 1;
const DOWN: u8 = 2;
const LEFT: u8 = 4;
const RIGHT: u8 = 8;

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
	// The rectangle of every pane whose border is drawn.
	let mut drawn = vec![];
	for pane in &panes {
		// The block only measures. vibez draws the border itself, so a pane
		// keeps its border cells when no border is drawn.
		let inner = Block::bordered()
			.padding(Padding::uniform(cfg.pane.padding))
			.inner(pane.rect);
		pane.item.draw(shared, cfg, inner, buf);
		// Without `[border] always`, only the focused pane has a border, and
		// only outside normal mode.
		if cfg.border.always || (pane.focused && shell.mode != Mode::Normal) {
			drawn.push(pane.rect);
			if pane.focused {
				focused = Some(pane.rect);
			}
		}
	}
	for r in &drawn {
		for p in edge(*r) {
			buf[p]
				.set_char(glyph(&cfg.border, lines(&drawn, p)))
				.set_fg(cfg.colors.border);
		}
	}
	if let Some(rect) = focused {
		tint(buf, rect, cfg.colors.border_focus);
		if let Some(step) = shell.step(cfg, now) {
			march(buf, rect, &drawn, &cfg.border, step);
		}
	}
	if let Some((text, _)) = shell.alert.as_ref().filter(|a| a.1 > now) {
		alert(buf, area, &drawn, text, cfg);
	}
}

fn on_edge(r: Rect, x: u16, y: u16) -> bool {
	x == r.x || x == r.right() - 1 || y == r.y || y == r.bottom() - 1
}

// The cells of a rectangle's border.
fn edge(r: Rect) -> impl Iterator<Item = Position> {
	r.positions().filter(move |p| on_edge(r, p.x, p.y))
}

// The directions a rectangle's border leaves one of its cells in. A cell
// inside the border has none.
fn strokes(r: Rect, p: Position) -> u8 {
	let (right, bottom) = (r.right() - 1, r.bottom() - 1);
	let row = p.y == r.y || p.y == bottom;
	let col = p.x == r.x || p.x == right;
	let way = |on: bool, way: u8| if on { way } else { 0 };
	way(row && p.x > r.x, LEFT)
		| way(row && p.x < right, RIGHT)
		| way(col && p.y > r.y, UP)
		| way(col && p.y < bottom, DOWN)
}

// The directions a drawn border line leaves a cell in. Neighbours overlap by
// one cell, and a shared cell adds up the lines of every pane on it. So its
// glyph never depends on the order the panes come in.
fn lines(drawn: &[Rect], p: Position) -> u8 {
	drawn
		.iter()
		.filter(|r| r.contains(p))
		.fold(0, |ways, r| ways | strokes(*r, p))
}

// Picks a cell's glyph from the directions a line leaves it in. A tee is
// named for the frame edge it sits on, so `tee_top` has no line going up.
fn glyph(set: &Border, ways: u8) -> char {
	let has = |way: u8| ways & way != 0;
	match (has(UP), has(DOWN), has(LEFT), has(RIGHT)) {
		(true, true, true, true) => set.cross,
		(false, true, true, true) => set.tee_top,
		(true, false, true, true) => set.tee_bottom,
		(true, true, false, true) => set.tee_left,
		(true, true, true, false) => set.tee_right,
		(false, true, false, true) => set.top_left,
		(false, true, true, false) => set.top_right,
		(true, false, false, true) => set.bottom_left,
		(true, false, true, false) => set.bottom_right,
		(_, _, false, false) => set.vertical,
		(false, false, _, _) => set.horizontal,
	}
}

// Colors every border cell of the focused pane, shared lines included.
fn tint(buf: &mut Buffer, r: Rect, color: Color) {
	for p in edge(r) {
		buf[p].set_fg(color);
	}
}

// A dash goes by the cell and not by its glyph. It replaces only a cell that
// is a plain line, so corners, tees, and crosses stay whole even in a set
// where they share a glyph with the lines. The top and bottom count the
// pattern from the cell after the left corner, and the sides count it from
// the row under the top corner. A step moves it one cell right and one down.
fn march(buf: &mut Buffer, r: Rect, drawn: &[Rect], set: &Border, step: u64) {
	let len = DASHES.len();
	let shift = (step % len as u64) as usize;
	for p in edge(r) {
		// A plain line is never a corner cell, so `i` is at least 1.
		let (i, dash) = match lines(drawn, p) {
			ways if ways == LEFT | RIGHT => (p.x - r.x, set.horizontal_dash),
			ways if ways == UP | DOWN => (p.y - r.y, set.vertical_dash),
			_ => continue,
		};
		if DASHES[(usize::from(i) - 1 + len - shift) % len] == b'x' {
			buf[p].set_char(dash);
		}
	}
}

fn alert(buf: &mut Buffer, area: Rect, drawn: &[Rect], text: &str, cfg: &Settings) {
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
	// A pane border on the frame's edge keeps its color under the box. Only
	// its glyph changes.
	let kept: Vec<_> = r
		.positions()
		.filter(|p| on_edge(area, p.x, p.y) && lines(drawn, *p) != 0)
		.map(|p| (p, buf[p].style()))
		.collect();
	// The box hides every pane line under it and draws its own, which are
	// never dashed. A pane line that ends at the box's edge joins it there:
	// the edge cell gains the direction of each outside neighbour whose line
	// points at it.
	Clear.render(r, buf);
	for p in edge(r) {
		let near = [
			(UP, DOWN, p.x, p.y.wrapping_sub(1)),
			(DOWN, UP, p.x, p.y + 1),
			(LEFT, RIGHT, p.x.wrapping_sub(1), p.y),
			(RIGHT, LEFT, p.x + 1, p.y),
		];
		let ways = near.iter().fold(strokes(r, p), |ways, &(way, back, x, y)| {
			let q = Position::new(x, y);
			let joins = !r.contains(q) && lines(drawn, q) & back != 0;
			if joins { ways | way } else { ways }
		});
		buf[p]
			.set_char(glyph(&cfg.border, ways))
			.set_fg(cfg.colors.border);
	}
	for (p, style) in kept {
		buf[p].set_style(style);
	}
	line.render(Rect::new(r.x + 1, r.y + 1, width - 2, 1), buf);
}
