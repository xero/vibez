//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::collections::HashMap;

use ratatui::layout::{Direction, Rect};
use ratatui_hypertile::{Hypertile, HypertileAction, PaneId, Towards, raw::Node};

/// The smallest pane, borders included. It is xero's now-playing mockup at
/// padding 0. Tune both here.
const MIN_WIDTH: u16 = 14;
const MIN_HEIGHT: u16 = 5;

/// The share of a split that one resize key moves its divider by.
const RESIZE_STEP: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
	Left,
	Down,
	Up,
	Right,
}

impl Dir {
	fn axis(self) -> (Direction, Towards) {
		match self {
			Dir::Left => (Direction::Horizontal, Towards::Start),
			Dir::Right => (Direction::Horizontal, Towards::End),
			Dir::Up => (Direction::Vertical, Towards::Start),
			Dir::Down => (Direction::Vertical, Towards::End),
		}
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Split {
	/// Top and bottom.
	Rows,
	/// Left and right.
	Cols,
}

/// One pane as the frame shows it.
pub struct Pane<'a, T> {
	/// Borders included. Neighbours overlap by one cell and share that line.
	pub rect: Rect,
	pub focused: bool,
	pub item: &'a T,
}

/// The pane tree. Each pane owns one `T`, so closing a pane drops its `T`.
/// Nothing outside this file touches the tiling crate.
pub struct Panes<T> {
	tiles: Hypertile,
	items: HashMap<PaneId, T>,
	area: Rect,
}

// The layout runs on an area one cell short each way, and every pane then
// draws one cell wider and taller. That overlap is the shared border.
fn tiled(area: Rect) -> Rect {
	Rect::new(
		area.x,
		area.y,
		area.width.saturating_sub(1),
		area.height.saturating_sub(1),
	)
}

fn fits(tiles: &Hypertile) -> bool {
	tiles
		.panes_iter()
		.all(|p| p.rect.width + 1 >= MIN_WIDTH && p.rect.height + 1 >= MIN_HEIGHT)
}

fn overlap(a: u16, a_len: u16, b: u16, b_len: u16) -> bool {
	a < b + b_len && b < a + a_len
}

/// Whether `b` touches the `dir` side of `a`.
fn borders(a: Rect, b: Rect, dir: Dir) -> bool {
	let rows = overlap(a.y, a.height, b.y, b.height);
	let cols = overlap(a.x, a.width, b.x, b.width);
	match dir {
		Dir::Left => b.right() == a.x && rows,
		Dir::Right => a.right() == b.x && rows,
		Dir::Up => b.bottom() == a.y && cols,
		Dir::Down => a.bottom() == b.y && cols,
	}
}

impl<T> Panes<T> {
	pub fn new(first: T) -> Self {
		let tiles = Hypertile::new();
		let items = tiles
			.focused_pane()
			.map(|id| (id, first))
			.into_iter()
			.collect();
		Self {
			tiles,
			items,
			area: Rect::default(),
		}
	}

	/// Lays the tree out for a frame of this size. Splits and resizes are
	/// judged against the last size given here.
	pub fn fit(&mut self, area: Rect) {
		self.area = area;
		self.tiles.compute_layout(tiled(area));
	}

	/// Every pane, or `None` when the frame is too small for the tree.
	pub fn panes(&self) -> Option<Vec<Pane<'_, T>>> {
		if !fits(&self.tiles) {
			return None;
		}
		self.tiles
			.panes_iter()
			.map(|p| {
				Some(Pane {
					rect: Rect::new(p.rect.x, p.rect.y, p.rect.width + 1, p.rect.height + 1),
					focused: p.is_focused,
					item: self.items.get(&p.id)?,
				})
			})
			.collect()
	}

	pub fn focused(&self) -> Option<&T> {
		self.items.get(&self.tiles.focused_pane()?)
	}

	pub fn focused_mut(&mut self) -> Option<&mut T> {
		self.items.get_mut(&self.tiles.focused_pane()?)
	}

	/// Runs `f` on every pane's item, with whether that pane has the focus.
	pub fn each_mut(&mut self, mut f: impl FnMut(&mut T, bool)) {
		let focused = self.tiles.focused_pane();
		for (id, item) in &mut self.items {
			f(item, Some(*id) == focused);
		}
	}

	// Runs a change on a copy of the tree and keeps it only when every pane
	// still meets the minimum size.
	fn attempt(&mut self, change: impl FnOnce(&mut Hypertile) -> bool) -> bool {
		let mut next = self.tiles.clone();
		if !change(&mut next) {
			return false;
		}
		next.compute_layout(tiled(self.area));
		if !fits(&next) {
			return false;
		}
		self.tiles = next;
		true
	}

	/// Splits the focused pane. The new pane takes the focus, and `make`
	/// builds its item from the old pane's.
	pub fn split(&mut self, how: Split, make: impl FnOnce(&T) -> T) {
		let Some(old) = self.tiles.focused_pane() else {
			return;
		};
		let direction = match how {
			Split::Rows => Direction::Vertical,
			Split::Cols => Direction::Horizontal,
		};
		let mut new = None;
		if !self.attempt(|t| {
			new = t.split_focused(direction).ok();
			new.is_some()
		}) {
			return;
		}
		if let (Some(new), Some(item)) = (new, self.items.get(&old).map(make)) {
			self.items.insert(new, item);
		}
	}

	/// Closes the focused pane. The last pane stays.
	pub fn close(&mut self) {
		if let Ok(gone) = self.tiles.close_focused() {
			self.items.remove(&gone);
			self.tiles.compute_layout(tiled(self.area));
		}
	}

	// The tiling crate picks a pane further along the axis even when the two
	// don't touch, so its pick counts only when it borders the focused pane.
	fn neighbour(&self, dir: Dir) -> Option<(PaneId, PaneId)> {
		let from = self.tiles.focused_pane()?;
		let (direction, towards) = dir.axis();
		let mut probe = self.tiles.clone();
		probe.apply_action(HypertileAction::FocusDirection { direction, towards });
		let to = probe.focused_pane().filter(|to| *to != from)?;
		borders(self.tiles.pane_rect(from)?, self.tiles.pane_rect(to)?, dir).then_some((from, to))
	}

	/// Moves the focus to the pane that borders the focused one on that side.
	pub fn focus(&mut self, dir: Dir) {
		if let Some((_, to)) = self.neighbour(dir) {
			let _ = self.tiles.focus_pane(to);
		}
	}

	/// Swaps the focused pane with the one that borders it on that side. The
	/// focus stays with the pane.
	pub fn swap(&mut self, dir: Dir) {
		if let Some((from, to)) = self.neighbour(dir) {
			let _ = self.tiles.swap_panes(from, to);
			self.tiles.compute_layout(tiled(self.area));
		}
	}

	/// Moves the focused pane's divider on that side one step that way. With
	/// no divider on that side, the one on the opposite side moves instead.
	pub fn resize(&mut self, dir: Dir) {
		let Some(path) = self
			.tiles
			.focused_pane()
			.and_then(|id| self.tiles.pane_path(id))
		else {
			return;
		};
		let (direction, towards) = dir.axis();
		// Every split above the pane on this axis, nearest first, as its depth
		// in the path, the branch the pane sits in, and its ratio. The tiling
		// crate's own resize reaches only the parent split and has no direction.
		let mut above = vec![];
		let mut node = self.tiles.root();
		for (depth, &branch) in path.iter().enumerate() {
			let Node::Split {
				direction: d,
				ratio,
				first,
				second,
			} = node
			else {
				break;
			};
			if *d == direction {
				above.push((depth, branch, *ratio));
			}
			node = if branch == 0 { first } else { second };
		}
		above.reverse();
		// A pane in a split's first branch has that split's divider on its
		// right or bottom side.
		let near = usize::from(towards == Towards::Start);
		let Some(&(depth, _, ratio)) = above
			.iter()
			.find(|s| s.1 == near)
			.or_else(|| above.iter().find(|s| s.1 != near))
		else {
			return;
		};
		let step = if towards == Towards::End {
			RESIZE_STEP
		} else {
			-RESIZE_STEP
		};
		self.attempt(|t| t.try_set_split_ratio(&path[..depth], ratio + step) == Ok(true));
	}
}
