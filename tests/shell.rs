//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

mod common;

use std::{
	fs,
	num::NonZeroU32,
	path::{Component, Path},
	time::{Duration, Instant},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend, buffer::Buffer, layout::Rect, style::Color};
use vibez::{
	app::{App, Event},
	config::{self, Alert, Animation, Colors, Pane, Settings},
	shell::{self, Mode},
};

// The player slice's tests use these.
use std::sync::mpsc;
use vibez::{
	model::Track,
	player::{self, Command, State},
};

// The playlist slice's tests use these.
use ratatui::style::Modifier;
use std::path::PathBuf;

// The tag slice's tests use these.
use vibez::model::tags::{Field, NO_FILE, NUMBER, Row, SEVERAL, TWO_TAGS, Tags, Value};

// The border tests use this.
use vibez::config::Border;

// The example settings test uses these.
use serde::de::value::MapDeserializer;
use serde::{
	Deserialize,
	de::{self, DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, Visitor},
	forward_to_deserialize_any,
};

// The album art tests use these.
use std::sync::Arc;
use vibez::{
	app::{self, Cover},
	art::{self, Depth, Pixels, Rgb},
};

// The reader panic test uses this.
use vibez::app::Read;

// The Synesthesia tests use these.
use vibez::synesthesia::{self, Look, Orientation};

// The default colors.
const BORDER: Color = Color::Reset;
const FOCUS: Color = Color::Cyan;

/// The app and a terminal that exists only in memory. It draws after every
/// key, as the loop does, and its clock moves only when a test moves it.
struct Ui {
	app: App,
	term: Terminal<TestBackend>,
	now: Instant,
}

impl Ui {
	fn new(width: u16, height: u16, settings: Settings) -> Self {
		let mut ui = Self {
			app: App::new(settings),
			term: Terminal::new(TestBackend::new(width, height)).unwrap(),
			now: Instant::now(),
		};
		ui.draw();
		ui
	}

	fn draw(&mut self) {
		let (app, now) = (&mut self.app, self.now);
		self.term
			.draw(|frame| shell::draw(&mut app.shell, &app.shared, &app.settings, frame, now))
			.unwrap();
	}

	fn press(&mut self, code: KeyCode, modifiers: KeyModifiers) {
		self.app
			.update(Event::Key(KeyEvent::new(code, modifiers)), self.now);
		self.draw();
	}

	fn code(&mut self, code: KeyCode) {
		self.press(code, KeyModifiers::NONE);
	}

	fn key(&mut self, key: char) {
		self.code(KeyCode::Char(key));
	}

	fn leader(&mut self, key: char) {
		self.press(KeyCode::Char('w'), KeyModifiers::CONTROL);
		self.key(key);
	}

	fn wait(&mut self, ms: u64) {
		self.now += Duration::from_millis(ms);
		self.draw();
	}

	fn resize(&mut self, width: u16, height: u16) {
		self.term.backend_mut().resize(width, height);
		self.draw();
	}

	fn buffer(&self) -> Buffer {
		self.term.backend().buffer().clone()
	}

	fn rows(&self) -> Vec<String> {
		let buf = self.term.backend().buffer();
		(0..buf.area.height)
			.map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect())
			.collect()
	}

	fn fg(&self, x: u16, y: u16) -> Color {
		self.term.backend().buffer()[(x, y)].fg
	}

	fn bg(&self, x: u16, y: u16) -> Color {
		self.term.backend().buffer()[(x, y)].bg
	}

	/// Which of these cells carry the default focus color.
	fn lit(&self, cells: &[(u16, u16)]) -> Vec<bool> {
		cells.iter().map(|&(x, y)| self.fg(x, y) == FOCUS).collect()
	}

	/// The column of the join in the top border and the row of the join in
	/// the right border.
	fn joins(&self) -> (Option<usize>, Option<usize>) {
		let rows = self.rows();
		(
			rows[0].chars().position(|c| c == '┬'),
			rows.iter().position(|row| row.ends_with('┤')),
		)
	}
}

/// The border on every pane in every mode, which the frames written before
/// `[border] always` expect.
fn bordered() -> Border {
	Border {
		always: true,
		..Border::default()
	}
}

/// Settings with no alert and no animation, for tests about neither.
fn quiet() -> Settings {
	Settings {
		border: bordered(),
		alert: Alert {
			duration_ms: 0,
			error_ms: 0,
			..Alert::default()
		},
		animation: Animation {
			enabled: false,
			..Animation::default()
		},
		..Settings::default()
	}
}

/// Four colors that are neither each other nor a default.
fn loud() -> Colors {
	Colors {
		border: Color::Magenta,
		border_focus: Color::Green,
		alert_fg: Color::Yellow,
		alert_bg: Color::Blue,
		artist: Color::Reset,
		title: Color::Reset,
		list_bar: Color::DarkGray,
		list_bar_selected: Color::Cyan,
		list_selected_bg: Color::Reset,
		list_muted: Color::Gray,
		list_accent: Color::Cyan,
		list_missing: Color::DarkGray,
	}
}

fn on_edge(r: Rect, x: u16, y: u16) -> bool {
	r.contains((x, y).into()) && (x == r.x || x == r.right() - 1 || y == r.y || y == r.bottom() - 1)
}

/// Every border cell on the focused pane's rectangle carries `focus`, and
/// every other border cell carries `border`.
fn assert_border_colors(ui: &Ui, panes: &[Rect], focused: Rect, border: Color, focus: Color) {
	let area = ui.term.backend().buffer().area;
	for p in area.positions() {
		if panes.iter().any(|r| on_edge(*r, p.x, p.y)) {
			let want = if on_edge(focused, p.x, p.y) {
				focus
			} else {
				border
			};
			assert_eq!(ui.fg(p.x, p.y), want, "border cell at {p}");
		}
	}
}

#[test]
fn pane_tree() {
	let one = [
		"┌─────────────────────────────┐",
		"│track metadata               │",
		"│                             │",
		"│                             │",
		"│                             │",
		"│                             │",
		"│                             │",
		"│                             │",
		"│                             │",
		"│                             │",
		"└─────────────────────────────┘",
	];
	let two = [
		"┌──────────────┬──────────────┐",
		"│track metadata│track metadata│",
		"│              │              │",
		"│              │              │",
		"│              │              │",
		"│              │              │",
		"│              │              │",
		"│              │              │",
		"│              │              │",
		"│              │              │",
		"└──────────────┴──────────────┘",
	];
	let three = [
		"┌──────────────┬──────────────┐",
		"│track metadata│track metadata│",
		"│              │              │",
		"│              │              │",
		"│              │              │",
		"│              ├──────────────┤",
		"│              │track metadata│",
		"│              │              │",
		"│              │              │",
		"│              │              │",
		"└──────────────┴──────────────┘",
	];

	// One focused pane showing now playing.
	let mut ui = Ui::new(31, 11, quiet());
	assert_eq!(ui.rows()[0], one[0]);
	assert_eq!(ui.rows()[1], "│now playing                  │");
	assert_eq!(ui.rows()[2..], one[2..]);
	assert_border_colors(
		&ui,
		&[Rect::new(0, 0, 31, 11)],
		Rect::new(0, 0, 31, 11),
		BORDER,
		FOCUS,
	);

	// A new pane shows the screen of the pane it came from, and it takes
	// the focus.
	ui.leader('n');
	assert_eq!(ui.rows(), one);
	ui.leader('v');
	assert_eq!(ui.rows(), two);
	assert_eq!(ui.lit(&[(0, 5), (30, 5)]), [false, true]);
	ui.leader('s');
	assert_eq!(ui.rows(), three);
	assert_eq!(ui.lit(&[(0, 5), (30, 2), (30, 7)]), [false, false, true]);

	// Close, down to the last pane, which stays.
	ui.leader('x');
	assert_eq!(ui.rows(), two);
	ui.leader('x');
	assert_eq!(ui.rows(), one);
	ui.leader('x');
	assert_eq!(ui.rows(), one);

	// The minimum is 14 columns by 5 rows, borders included. A 27 by 9
	// frame splits once each way and no further.
	let cols = [
		"┌────────────┬────────────┐",
		"│now playing │now playing │",
		"│            │            │",
		"│            │            │",
		"│            │            │",
		"│            │            │",
		"│            │            │",
		"│            │            │",
		"└────────────┴────────────┘",
	];
	let rows = [
		"┌────────────┬────────────┐",
		"│now playing │now playing │",
		"│            │            │",
		"│            │            │",
		"│            ├────────────┤",
		"│            │now playing │",
		"│            │            │",
		"│            │            │",
		"└────────────┴────────────┘",
	];
	let mut ui = Ui::new(27, 9, quiet());
	ui.leader('v');
	assert_eq!(ui.rows(), cols);
	ui.leader('v');
	assert_eq!(ui.rows(), cols);
	ui.leader('s');
	assert_eq!(ui.rows(), rows);
	ui.leader('s');
	assert_eq!(ui.rows(), rows);

	// One column short, the same tree doesn't fit. The frame holds the
	// notice and nothing else, and growing back restores the layout.
	ui.resize(26, 9);
	let frame = ui.rows();
	let shown: Vec<&str> = frame
		.iter()
		.map(|r| r.trim())
		.filter(|r| !r.is_empty())
		.collect();
	assert_eq!(shown, ["terminal too small"]);
	ui.resize(27, 9);
	assert_eq!(ui.rows(), rows);

	// At 26 columns the second pane would be 13 wide, so the split is refused.
	let mut ui = Ui::new(26, 9, quiet());
	let before = ui.buffer();
	ui.leader('v');
	assert_eq!(ui.buffer(), before);
}

#[test]
fn focus_and_move() {
	// xero's example: three panes in a row, and the first one moves right.
	let mut ui = Ui::new(61, 5, quiet());
	ui.leader('v');
	ui.leader('p');
	ui.leader('v');
	ui.leader('p');
	let start = [
		"┌─────────────────────────────┬──────────────┬──────────────┐",
		"│now playing                  │album art     │synesthesia   │",
		"│                             │              │              │",
		"│                             │              │              │",
		"└─────────────────────────────┴──────────────┴──────────────┘",
	];
	// One cell on each pane's top edge that no other pane shares.
	let tops = [(15, 0), (37, 0), (52, 0)];
	assert_eq!(ui.rows(), start);
	assert_eq!(ui.lit(&tops), [false, false, true]);

	// Focus mode walks the row with both forms of each key and stops at
	// the ends.
	ui.leader('f');
	ui.key('h');
	assert_eq!(ui.lit(&tops), [false, true, false]);
	ui.code(KeyCode::Left);
	assert_eq!(ui.lit(&tops), [true, false, false]);
	ui.key('h');
	ui.code(KeyCode::Left);
	assert_eq!(ui.lit(&tops), [true, false, false]);
	ui.key('l');
	assert_eq!(ui.lit(&tops), [false, true, false]);
	ui.code(KeyCode::Right);
	assert_eq!(ui.lit(&tops), [false, false, true]);
	ui.key('l');
	ui.code(KeyCode::Right);
	assert_eq!(ui.lit(&tops), [false, false, true]);
	ui.key('h');
	ui.key('h');
	assert_eq!(ui.rows(), start);

	// Move mode swaps the pane with its neighbour, and the focus goes with it.
	ui.leader('m');
	ui.key('l');
	assert_eq!(
		ui.rows(),
		[
			"┌─────────────────────────────┬──────────────┬──────────────┐",
			"│album art                    │now playing   │synesthesia   │",
			"│                             │              │              │",
			"│                             │              │              │",
			"└─────────────────────────────┴──────────────┴──────────────┘",
		]
	);
	assert_eq!(ui.lit(&tops), [false, true, false]);
	ui.code(KeyCode::Right);
	let end = [
		"┌─────────────────────────────┬──────────────┬──────────────┐",
		"│album art                    │synesthesia   │now playing   │",
		"│                             │              │              │",
		"│                             │              │              │",
		"└─────────────────────────────┴──────────────┴──────────────┘",
	];
	assert_eq!(ui.rows(), end);
	assert_eq!(ui.lit(&tops), [false, false, true]);

	// No pane borders it on the right, above, or below, so nothing moves.
	let before = ui.buffer();
	for key in [
		KeyCode::Char('l'),
		KeyCode::Right,
		KeyCode::Char('k'),
		KeyCode::Up,
	] {
		ui.code(key);
		assert_eq!(ui.buffer(), before);
	}
	for key in [KeyCode::Char('j'), KeyCode::Down] {
		ui.code(key);
		assert_eq!(ui.buffer(), before);
	}
	ui.key('h');
	ui.code(KeyCode::Left);
	assert_eq!(ui.rows(), start);
	assert_eq!(ui.lit(&tops), [true, false, false]);

	// A full-height pane on the left of two stacked ones.
	let mut ui = Ui::new(41, 11, quiet());
	ui.leader('v');
	ui.leader('p');
	ui.leader('s');
	ui.leader('p');
	assert_eq!(
		ui.rows(),
		[
			"┌───────────────────┬───────────────────┐",
			"│now playing        │album art          │",
			"│                   │                   │",
			"│                   │                   │",
			"│                   │                   │",
			"│                   ├───────────────────┤",
			"│                   │synesthesia        │",
			"│                   │                   │",
			"│                   │                   │",
			"│                   │                   │",
			"└───────────────────┴───────────────────┘",
		]
	);
	// The left pane, the top-right pane, and the bottom-right pane.
	let sides = [(0, 5), (40, 2), (40, 7)];
	assert_eq!(ui.lit(&sides), [false, false, true]);
	ui.leader('f');
	ui.key('k');
	assert_eq!(ui.lit(&sides), [false, true, false]);
	ui.key('j');
	assert_eq!(ui.lit(&sides), [false, false, true]);
	ui.code(KeyCode::Up);
	assert_eq!(ui.lit(&sides), [false, true, false]);
	ui.code(KeyCode::Down);
	assert_eq!(ui.lit(&sides), [false, false, true]);
	ui.key('h');
	assert_eq!(ui.lit(&sides), [true, false, false]);

	// The left pane touches the top and the bottom of the frame. The panes
	// on its right sit higher and lower than its middle, and they still
	// aren't above or below it.
	let before = ui.buffer();
	for key in [
		KeyCode::Char('k'),
		KeyCode::Up,
		KeyCode::Char('j'),
		KeyCode::Down,
		KeyCode::Char('h'),
		KeyCode::Left,
	] {
		ui.code(key);
		assert_eq!(ui.buffer(), before);
	}
	ui.leader('m');
	for key in [
		KeyCode::Char('k'),
		KeyCode::Up,
		KeyCode::Char('j'),
		KeyCode::Down,
		KeyCode::Char('h'),
		KeyCode::Left,
	] {
		ui.code(key);
		assert_eq!(ui.buffer(), before);
	}
}

#[test]
fn resize() {
	// A full-height pane on the left of two stacked ones. The focus is on
	// the bottom-right pane. A step is 0.05 of a split: 4 of the 80 columns
	// the panes tile, and 1 of the 20 rows.
	let mut ui = Ui::new(81, 21, quiet());
	ui.leader('v');
	ui.leader('s');
	ui.leader('r');
	assert_eq!(ui.joins(), (Some(40), Some(10)));

	// The divider above the pane moves up. The pane has none below, so
	// down moves the same divider down.
	ui.key('k');
	assert_eq!(ui.joins(), (Some(40), Some(9)));
	ui.code(KeyCode::Up);
	assert_eq!(ui.joins(), (Some(40), Some(8)));
	ui.key('j');
	assert_eq!(ui.joins(), (Some(40), Some(9)));
	ui.code(KeyCode::Down);
	assert_eq!(ui.joins(), (Some(40), Some(10)));

	// The divider on its left belongs to the root split, two levels up.
	ui.key('h');
	assert_eq!(ui.joins(), (Some(36), Some(10)));
	ui.code(KeyCode::Left);
	assert_eq!(ui.joins(), (Some(32), Some(10)));
	ui.key('l');
	assert_eq!(ui.joins(), (Some(36), Some(10)));
	ui.code(KeyCode::Right);
	assert_eq!(ui.joins(), (Some(40), Some(10)));

	// Six steps up leave the top-right pane 5 rows tall, the minimum. A
	// seventh would leave it 4, so it changes nothing.
	for _ in 0..6 {
		ui.key('k');
	}
	assert_eq!(ui.joins(), (Some(40), Some(4)));
	let before = ui.buffer();
	ui.key('k');
	assert_eq!(ui.buffer(), before);
	ui.code(KeyCode::Up);
	assert_eq!(ui.buffer(), before);

	// The left pane has no divider above or below it.
	ui.leader('f');
	ui.key('h');
	ui.leader('r');
	let before = ui.buffer();
	for key in [
		KeyCode::Char('k'),
		KeyCode::Up,
		KeyCode::Char('j'),
		KeyCode::Down,
	] {
		ui.code(key);
		assert_eq!(ui.buffer(), before);
	}
	// Its one divider is on its right. Left has none, so left moves that
	// divider left.
	ui.key('l');
	assert_eq!(ui.joins(), (Some(44), Some(4)));
	ui.key('h');
	assert_eq!(ui.joins(), (Some(40), Some(4)));

	// Three panes in a row, with the focus on the right one. Two splits
	// sit above it on this axis, and its own divider is the nearer one: the
	// inner split's, which tiles the right 40 columns, so a step is 2.
	let mut ui = Ui::new(81, 21, quiet());
	ui.leader('v');
	ui.leader('v');
	ui.leader('r');
	let dividers = |ui: &Ui| -> Vec<usize> {
		let top = ui.rows().remove(0);
		top.chars()
			.enumerate()
			.filter_map(|(x, c)| (c == '┬').then_some(x))
			.collect()
	};
	assert_eq!(dividers(&ui), [40, 60]);
	// The divider on its left moves, and the far one stays.
	ui.key('h');
	assert_eq!(dividers(&ui), [40, 58]);
	// It has none on its right, so right moves the same divider back.
	ui.key('l');
	assert_eq!(dividers(&ui), [40, 60]);
}

#[test]
fn modes_and_screens() {
	let mut ui = Ui::new(41, 11, quiet());
	assert_eq!(ui.app.shell.mode(), Mode::Normal);

	// The leader and a mode key enter the mode, and it holds until Esc.
	for (key, mode) in [('f', Mode::Focus), ('r', Mode::Resize), ('m', Mode::Move)] {
		ui.leader(key);
		assert_eq!(ui.app.shell.mode(), mode);
		for key in ['h', 'z', 'j', 'f'] {
			ui.key(key);
			assert_eq!(ui.app.shell.mode(), mode);
		}
		ui.code(KeyCode::Esc);
		assert_eq!(ui.app.shell.mode(), Mode::Normal);
	}

	// The leader works inside a mode. A mode key switches straight over,
	// and any other leader key acts and leaves the mode alone.
	ui.leader('f');
	ui.leader('m');
	assert_eq!(ui.app.shell.mode(), Mode::Move);
	ui.leader('f');
	let before = ui.buffer();
	ui.leader('s');
	assert_eq!(ui.app.shell.mode(), Mode::Focus);
	assert_eq!(
		ui.rows(),
		[
			"┌───────────────────────────────────────┐",
			"│now playing                            │",
			"│                                       │",
			"│                                       │",
			"│                                       │",
			"├───────────────────────────────────────┤",
			"│now playing                            │",
			"│                                       │",
			"│                                       │",
			"│                                       │",
			"└───────────────────────────────────────┘",
		]
	);

	// Esc after the leader cancels it. The mode is still focus: `s` no
	// longer splits, and `k` moves the focus up.
	let split = ui.buffer();
	ui.press(KeyCode::Char('w'), KeyModifiers::CONTROL);
	ui.code(KeyCode::Esc);
	assert_eq!(ui.app.shell.mode(), Mode::Focus);
	ui.key('s');
	assert_eq!(ui.buffer(), split);
	assert_eq!(ui.lit(&[(40, 2), (40, 7)]), [false, true]);
	ui.key('k');
	assert_eq!(ui.lit(&[(40, 2), (40, 7)]), [true, false]);
	ui.leader('x');
	assert_eq!(ui.buffer(), before);
	ui.code(KeyCode::Esc);
	assert_eq!(ui.app.shell.mode(), Mode::Normal);

	// In normal mode every key but the leader belongs to the screen. The
	// keys that split, close, quit, and steer elsewhere do nothing here.
	for key in ['s', 'v', 'x', 'q', 'f', 'h', 'n'].map(KeyCode::Char) {
		ui.code(key);
		assert_eq!(ui.buffer(), before);
	}
	ui.code(KeyCode::Esc);
	ui.code(KeyCode::Left);
	ui.press(KeyCode::Char('w'), KeyModifiers::CONTROL);
	ui.code(KeyCode::Esc);
	ui.key('s');
	assert_eq!(ui.buffer(), before);
	assert_eq!(ui.app.shell.mode(), Mode::Normal);
	assert!(!ui.app.quit());

	// The leader and `n` or `p` step through the five screens and wrap.
	let mut ui = Ui::new(31, 7, quiet());
	let shows = |ui: &Ui, name: &str| assert_eq!(ui.rows()[1], format!("│{name:29}│"));
	shows(&ui, "now playing");
	for name in [
		"track metadata",
		"playlists · 0",
		"synesthesia",
		"album art",
		"now playing",
	] {
		ui.leader('n');
		shows(&ui, name);
	}
	for name in [
		"album art",
		"synesthesia",
		"playlists · 0",
		"track metadata",
		"now playing",
	] {
		ui.leader('p');
		shows(&ui, name);
	}

	// Two panes show one screen, and each changes on its own.
	ui.leader('v');
	assert_eq!(ui.rows()[1], "│now playing   │now playing   │");
	ui.leader('n');
	assert_eq!(ui.rows()[1], "│now playing   │track metadata│");
}

#[test]
fn alert() {
	let plain = [
		"┌─────────────────────────────┐",
		"│now playing                  │",
		"│                             │",
		"│                             │",
		"│                             │",
		"│                             │",
		"└─────────────────────────────┘",
	];
	let focus = [
		"┌─────────────────────────────┐",
		"│now playing                  │",
		"│                             │",
		"│                             │",
		"│                ┌────────────┤",
		"│                │ focus mode │",
		"└────────────────┴────────────┘",
	];
	let settings = |show_normal| Settings {
		border: bordered(),
		colors: loud(),
		alert: Alert {
			show_normal,
			..Alert::default()
		},
		animation: Animation {
			enabled: false,
			..Animation::default()
		},
		..Settings::default()
	};
	let colors = loud();

	// The alert draws over the bottom-right corner and joins the frame.
	let mut ui = Ui::new(31, 7, settings(false));
	assert_eq!(ui.rows(), plain);
	ui.leader('f');
	assert_eq!(ui.rows(), focus);

	// Its text and its blank cells carry the alert colors. Its own top and
	// left lines carry the border color. The frame cells it joins keep
	// theirs, and here that is the focus color.
	for x in 18..=29 {
		assert_eq!(
			(ui.fg(x, 5), ui.bg(x, 5)),
			(colors.alert_fg, colors.alert_bg)
		);
	}
	for (x, y) in (17..=29).map(|x| (x, 4)).chain([(17, 5)]) {
		assert_eq!(ui.fg(x, y), colors.border, "alert line at {x},{y}");
	}
	for (x, y) in (17..=30).map(|x| (x, 6)).chain([(30, 4), (30, 5)]) {
		assert_eq!(ui.fg(x, y), colors.border_focus, "frame cell at {x},{y}");
	}

	// It lasts 1000 ms.
	ui.wait(999);
	assert_eq!(ui.rows(), focus);
	ui.wait(1);
	assert_eq!(ui.rows(), plain);

	ui.leader('r');
	assert_eq!(
		ui.rows()[4..],
		[
			"│               ┌─────────────┤",
			"│               │ resize mode │",
			"└───────────────┴─────────────┘",
		]
	);
	ui.leader('m');
	assert_eq!(
		ui.rows()[4..],
		[
			"│                 ┌───────────┤",
			"│                 │ move mode │",
			"└─────────────────┴───────────┘",
		]
	);

	// Going back to normal takes the alert away.
	ui.code(KeyCode::Esc);
	assert_eq!(ui.rows(), plain);

	// With `show_normal` on, normal mode gets an alert too.
	let mut ui = Ui::new(31, 7, settings(true));
	ui.leader('f');
	ui.code(KeyCode::Esc);
	assert_eq!(
		ui.rows()[4..],
		[
			"│               ┌─────────────┤",
			"│               │ normal mode │",
			"└───────────────┴─────────────┘",
		]
	);
	ui.wait(1000);
	assert_eq!(ui.rows(), plain);
}

#[test]
fn error_alert() {
	let settings = |error_ms| Settings {
		border: bordered(),
		colors: loud(),
		alert: Alert {
			error_ms,
			..Alert::default()
		},
		animation: Animation {
			enabled: false,
			..Animation::default()
		},
		..Settings::default()
	};
	let colors = loud();
	let error = |ui: &mut Ui, text: &str| {
		let event = player::Event::Error(text.into());
		ui.app.update(Event::Player(event), ui.now);
		ui.draw();
	};

	// A player error shows in the alert, in the frame's bottom-right
	// corner, and line 1 keeps the track. The text is 10 cells and 11
	// bytes, and the box is as wide as the cells.
	let mut ui = Ui::new(31, 7, settings(3000));
	ui.app.shared.track = Some(Track {
		title: "jane doe".into(),
		..Track::default()
	});
	ui.draw();
	let plain = ui.rows();
	assert_eq!(plain[1], "│jane doe                     │");
	let shown = [
		"│                ┌────────────┤",
		"│                │ bad: é.wav │",
		"└────────────────┴────────────┘",
	];
	error(&mut ui, "bad: é.wav");
	assert_eq!(ui.rows()[..4], plain[..4]);
	assert_eq!(ui.rows()[4..], shown);
	for x in 18..=29 {
		assert_eq!(
			(ui.fg(x, 5), ui.bg(x, 5)),
			(colors.alert_fg, colors.alert_bg)
		);
	}

	// It lasts `error_ms`.
	ui.wait(2999);
	assert_eq!(ui.rows()[4..], shown);
	ui.wait(1);
	assert_eq!(ui.rows(), plain);

	// An error replaces a mode alert and starts its own time: it is still
	// up when the mode alert's 1000 ms have passed.
	ui.leader('f');
	assert_eq!(ui.rows()[5], "│                │ focus mode │");
	ui.wait(999);
	error(&mut ui, "bad: é.wav");
	assert_eq!(ui.rows()[4..], shown);
	ui.wait(1);
	assert_eq!(ui.rows()[4..], shown);
	// A mode alert replaces an error the same way: it is gone after its
	// own 1000 ms, with most of the error's time left.
	ui.leader('m');
	assert_eq!(ui.rows()[5], "│                 │ move mode │");
	ui.wait(1000);
	assert_eq!(ui.rows(), plain);

	// With `error_ms` at zero an error draws nothing.
	let mut ui = Ui::new(31, 7, settings(0));
	let before = ui.buffer();
	error(&mut ui, "bad: é.wav");
	assert_eq!(ui.buffer(), before);

	// An error wider than the frame is cut at the right, and its box is as
	// wide as the frame.
	let mut ui = Ui::new(31, 7, settings(3000));
	error(&mut ui, "abcdefghijklmnopqrstuvwxyz0123456789");
	assert_eq!(
		ui.rows()[4..],
		[
			"├─────────────────────────────┤",
			"│ abcdefghijklmnopqrstuvwxyz01│",
			"└─────────────────────────────┘",
		]
	);

	// A frame of the minimum width, 14 columns, is one short of the resize
	// alert, which shows cut to fit.
	let mut ui = Ui::new(14, 5, settings(3000));
	ui.leader('r');
	assert_eq!(
		ui.rows(),
		[
			"┌────────────┐",
			"│now playing │",
			"├────────────┤",
			"│ resize mode│",
			"└────────────┘",
		]
	);

	// A control character in an error, as a file's name can hold one, shows
	// as a space. The box is as wide as the text it shows.
	let mut ui = Ui::new(31, 7, settings(3000));
	error(&mut ui, "bad: a\tb\u{1b}c\nd");
	assert_eq!(
		ui.rows()[4..],
		[
			"│              ┌──────────────┤",
			"│              │ bad: a b c d │",
			"└──────────────┴──────────────┘",
		]
	);
}

#[test]
fn border_and_padding() {
	let no_alert = Alert {
		duration_ms: 0,
		..Alert::default()
	};
	let solid = [
		"┌──────────────┐",
		"│now playing   │",
		"│              │",
		"│              │",
		"└──────────────┘",
	];
	let middle = &solid[1..4];

	// xero's three frames. The dashes run along the top and bottom edges
	// and shift one cell every 100 ms. The sides run the same pattern from
	// the row under the top corners, and it shifts one row down. xero said
	// of the sides: "i forgot to draw the verticle dashes in my origional
	// example animations. but it's the same idea as the horizontal ones".
	// The pane has three side rows, so one is dashed at a time, and `side`
	// is its row in the frame.
	let mut ui = Ui::new(
		16,
		5,
		Settings {
			border: bordered(),
			alert: no_alert.clone(),
			..Settings::default()
		},
	);
	assert_eq!(ui.rows(), solid);
	ui.leader('f');
	let frame = |ui: &Ui, top: &str, bottom: &str, side: usize| {
		let rows = ui.rows();
		assert_eq!((rows[0].as_str(), rows[4].as_str()), (top, bottom));
		for (y, row) in (1..).zip(middle) {
			let glyph = if y == side { "┆" } else { "│" };
			assert_eq!(rows[y], row.replace('│', glyph));
		}
	};
	frame(&ui, "┌┄─────┄────┄──┐", "└┄─────┄────┄──┘", 1);
	ui.wait(99);
	frame(&ui, "┌┄─────┄────┄──┐", "└┄─────┄────┄──┘", 1);
	ui.wait(1);
	frame(&ui, "┌─┄─────┄────┄─┐", "└─┄─────┄────┄─┘", 2);
	ui.wait(100);
	frame(&ui, "┌──┄─────┄────┄┐", "└──┄─────┄────┄┘", 3);

	// No dashes in normal mode, and none with the animation off.
	ui.code(KeyCode::Esc);
	assert_eq!(ui.rows(), solid);
	let mut ui = Ui::new(16, 5, quiet());
	ui.leader('f');
	ui.wait(100);
	assert_eq!(ui.rows(), solid);

	// Three panes: one across the top and two under it. The focus starts
	// on the bottom-right pane, in normal mode.
	let mut ui = Ui::new(
		29,
		9,
		Settings {
			border: bordered(),
			colors: loud(),
			alert: no_alert,
			..Settings::default()
		},
	);
	ui.leader('s');
	ui.leader('v');
	assert_eq!(
		ui.rows(),
		[
			"┌───────────────────────────┐",
			"│now playing                │",
			"│                           │",
			"│                           │",
			"├─────────────┬─────────────┤",
			"│now playing  │now playing  │",
			"│             │             │",
			"│             │             │",
			"└─────────────┴─────────────┘",
		]
	);
	let (top, left, right) = (
		Rect::new(0, 0, 29, 5),
		Rect::new(0, 4, 15, 5),
		Rect::new(14, 4, 15, 5),
	);
	let colors = loud();
	// The focus color covers the lines the focused pane shares with both
	// neighbours.
	assert_border_colors(
		&ui,
		&[top, left, right],
		right,
		colors.border,
		colors.border_focus,
	);

	// With the focus on the top pane, its bottom edge is the line it
	// shares. The dashes skip the join in it, and the other panes' edges
	// stay solid.
	ui.leader('f');
	ui.key('k');
	let rows = ui.rows();
	assert_eq!(rows[0], "┌┄─────┄────┄──┄─────┄────┄─┐");
	assert_eq!(rows[4], "├┄─────┄────┄─┬┄─────┄────┄─┤");
	ui.wait(200);
	let rows = ui.rows();
	assert_eq!(rows[0], "┌──┄─────┄────┄──┄─────┄────┐");
	assert_eq!(rows[4], "├──┄─────┄────┬──┄─────┄────┤");
	assert_eq!(
		rows[5..],
		[
			"│now playing  │now playing  │",
			"│             │             │",
			"│             │             │",
			"└─────────────┴─────────────┘",
		]
	);
	assert_border_colors(
		&ui,
		&[top, left, right],
		top,
		colors.border,
		colors.border_focus,
	);

	// Padding 1 leaves a blank cell on each side of the content and a
	// blank row above and below it. Padding 0, in every frame above,
	// leaves none.
	let mut ui = Ui::new(
		18,
		7,
		Settings {
			pane: Pane { padding: 1 },
			..quiet()
		},
	);
	ui.leader('n');
	ui.leader('n');
	assert_eq!(
		ui.rows(),
		[
			"┌────────────────┐",
			"│                │",
			"│ playlists · 0  │",
			"│                │",
			"│ (empty)        │",
			"│                │",
			"└────────────────┘",
		]
	);
}

#[test]
fn config() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("config");
	fs::create_dir_all(&dir).unwrap();

	// With no file, every key takes its default.
	let defaults = Settings {
		pane: Pane { padding: 0 },
		border: Border::default(),
		colors: Colors {
			border: Color::Reset,
			border_focus: Color::Cyan,
			alert_fg: Color::Black,
			alert_bg: Color::Cyan,
			artist: Color::Reset,
			title: Color::Reset,
			list_bar: Color::DarkGray,
			list_bar_selected: Color::Cyan,
			list_selected_bg: Color::Reset,
			list_muted: Color::Gray,
			list_accent: Color::Cyan,
			list_missing: Color::DarkGray,
		},
		alert: Alert {
			duration_ms: 1000,
			show_normal: false,
			error_ms: 3000,
		},
		animation: Animation {
			enabled: true,
			interval_ms: NonZeroU32::new(100).unwrap(),
		},
		library: config::Library {
			path: None,
			playlists: None,
			defaulted: false,
		},
		list: config::List { scrolloff: 3 },
		symbols: config::Symbols {
			previous: "|<".into(),
			rewind: "<<".into(),
			play: ">".into(),
			pause: "||".into(),
			stop: "[]".into(),
			forward: ">>".into(),
			next: ">|".into(),
			head: "|".into(),
			track: "-".into(),
			silent: "[no sound]".into(),
			bar: "┃".into(),
			list: "▶".into(),
			playing: "●".into(),
			scroll_track: "▏".into(),
			scroll_thumb: "▎".into(),
			ellipsis: "…".into(),
			separator: "·".into(),
			back: "‹".into(),
			cursor: "▏".into(),
			unsaved: "*".into(),
		},
		art: config::Art {
			style: art::Style::Half,
			cell_aspect: 0.5,
			colors: Depth::Truecolor,
		},
		synesthesia: config::Synesthesia {
			mode: synesthesia::Mode::Bars,
			style: art::Style::Braille,
			goniometer: Orientation::Vertical,
			gradient: vec![
				[0x3d, 0x59, 0xa1],
				[0x7a, 0xa2, 0xf7],
				[0x7d, 0xcf, 0xff],
				[0xbb, 0x9a, 0xf7],
				[0xf7, 0x76, 0x8e],
			],
		},
		keys: config::Keys {
			leader: "C-w".parse().unwrap(),
		},
	};
	let missing = dir.join("missing.toml");
	let _ = fs::remove_file(&missing);
	assert_eq!(config::read(&missing, false).unwrap(), defaults);

	// A file sets every key. The colors are a hex value, two ANSI names,
	// and `reset`.
	let file = dir.join("settings.toml");
	fs::write(
		&file,
		r##"
[pane]
padding = 2

[colors]
border = "#102030"
border_focus = "light-red"
alert_fg = "reset"
alert_bg = "magenta"

[alert]
duration_ms = 250
show_normal = true
error_ms = 4500

[animation]
enabled = false
interval_ms = 40
"##,
	)
	.unwrap();
	assert_eq!(
		config::read(&file, true).unwrap(),
		Settings {
			pane: Pane { padding: 2 },
			border: Border::default(),
			colors: Colors {
				border: Color::Rgb(0x10, 0x20, 0x30),
				border_focus: Color::LightRed,
				alert_fg: Color::Reset,
				alert_bg: Color::Magenta,
				artist: Color::Reset,
				title: Color::Reset,
				list_bar: Color::DarkGray,
				list_bar_selected: Color::Cyan,
				list_selected_bg: Color::Reset,
				list_muted: Color::Gray,
				list_accent: Color::Cyan,
				list_missing: Color::DarkGray,
			},
			alert: Alert {
				duration_ms: 250,
				show_normal: true,
				error_ms: 4500,
			},
			animation: Animation {
				enabled: false,
				interval_ms: NonZeroU32::new(40).unwrap(),
			},
			library: config::Library {
				path: None,
				playlists: None,
				defaulted: false,
			},
			list: config::List { scrolloff: 3 },
			symbols: config::Symbols {
				previous: "|<".into(),
				rewind: "<<".into(),
				play: ">".into(),
				pause: "||".into(),
				stop: "[]".into(),
				forward: ">>".into(),
				next: ">|".into(),
				head: "|".into(),
				track: "-".into(),
				silent: "[no sound]".into(),
				bar: "┃".into(),
				list: "▶".into(),
				playing: "●".into(),
				scroll_track: "▏".into(),
				scroll_thumb: "▎".into(),
				ellipsis: "…".into(),
				separator: "·".into(),
				back: "‹".into(),
				cursor: "▏".into(),
				unsaved: "*".into(),
			},
			art: config::Art {
				style: art::Style::Half,
				cell_aspect: 0.5,
				colors: Depth::Truecolor,
			},
			synesthesia: config::Synesthesia {
				mode: synesthesia::Mode::Bars,
				style: art::Style::Braille,
				goniometer: Orientation::Vertical,
				gradient: vec![
					[0x3d, 0x59, 0xa1],
					[0x7a, 0xa2, 0xf7],
					[0x7d, 0xcf, 0xff],
					[0xbb, 0x9a, 0xf7],
					[0xf7, 0x76, 0x8e],
				],
			},
			keys: config::Keys {
				leader: "C-w".parse().unwrap(),
			},
		}
	);
}

#[test]
fn now_playing() {
	let colors = Colors {
		artist: Color::Magenta,
		title: Color::Yellow,
		..Colors::default()
	};
	let mut ui = Ui::new(
		25,
		5,
		Settings {
			colors: colors.clone(),
			..quiet()
		},
	);
	let top = "┌───────────────────────┐";
	let blank = "│                       │";
	let bottom = "└───────────────────────┘";

	// With no track the pane holds the placeholder.
	assert_eq!(
		ui.rows(),
		[top, "│now playing            │", blank, blank, bottom]
	);

	// xero's mockup: the artist and the title, the playhead between the
	// rewind and fast-forward glyphs, and the four buttons spread out.
	ui.app.shared.track = Some(Track {
		path: "jane doe.mp3".into(),
		artist: Some("converge".into()),
		title: "jane doe".into(),
		album: None,
		length: Duration::from_secs(100),
		missing: false,
	});
	ui.draw();
	assert_eq!(
		ui.rows(),
		[
			top,
			"│converge jane doe      │",
			"│<< |---------------- >>│",
			"│|<     >      []     >|│",
			bottom,
		]
	);
	for x in 1..=8 {
		assert_eq!(ui.fg(x, 1), colors.artist, "artist cell {x}");
	}
	for x in 10..=17 {
		assert_eq!(ui.fg(x, 1), colors.title, "title cell {x}");
	}

	// The head's column follows the position over the length: the first
	// of its 17 cells at the start, the ninth at the middle, and the last
	// at the end and past it.
	for (seconds, row) in [
		(50, "│<< --------|-------- >>│"),
		(100, "│<< ----------------| >>│"),
		(105, "│<< ----------------| >>│"),
		(0, "│<< |---------------- >>│"),
	] {
		ui.app.shared.position = Duration::from_secs(seconds);
		ui.draw();
		assert_eq!(ui.rows()[2], row, "at {seconds} s");
	}

	// The second button is the pause glyph only while a track plays. Play
	// and pause share a slot two cells wide, so the other buttons stay put.
	ui.app.shared.state = State::Playing;
	ui.draw();
	assert_eq!(ui.rows()[3], "│|<     ||     []     >|│");
	ui.app.shared.state = State::Paused;
	ui.draw();
	assert_eq!(ui.rows()[3], "│|<     >      []     >|│");

	// With no sound device the marker and one space start line 1, before
	// the artist and the title. The marker is plain text.
	ui.app.shared.silent = true;
	ui.draw();
	assert_eq!(
		ui.rows(),
		[
			top,
			"│[no sound] converge jan│",
			"│<< |---------------- >>│",
			"│|<     >      []     >|│",
			bottom,
		]
	);
	for x in 1..=11 {
		assert_eq!(ui.fg(x, 1), Color::Reset, "marker cell {x}");
	}
	assert_eq!(ui.fg(12, 1), colors.artist);
	// With no track they come before the placeholder, and no playhead and
	// no buttons are drawn.
	ui.app.shared.track = None;
	ui.draw();
	assert_eq!(
		ui.rows(),
		[top, "│[no sound] now playing │", blank, blank, bottom]
	);

	// Every glyph comes from the settings.
	let [
		previous,
		rewind,
		play,
		pause,
		stop,
		forward,
		next,
		head,
		track,
	] = ["B", "R", "P", "H", "S", "F", "N", "o", "="].map(String::from);
	let mut ui = Ui::new(
		25,
		5,
		Settings {
			symbols: config::Symbols {
				previous,
				rewind,
				play,
				pause,
				stop,
				forward,
				next,
				head,
				track,
				silent: String::new(),
				bar: "┃".into(),
				list: "▶".into(),
				playing: "●".into(),
				scroll_track: "▏".into(),
				scroll_thumb: "▎".into(),
				ellipsis: "…".into(),
				separator: "·".into(),
				back: "‹".into(),
				cursor: "▏".into(),
				unsaved: "*".into(),
			},
			..quiet()
		},
	);
	ui.app.shared.track = Some(Track {
		title: "jane doe".into(),
		length: Duration::from_secs(100),
		..Track::default()
	});
	ui.app.shared.position = Duration::from_secs(50);
	ui.draw();
	assert_eq!(
		ui.rows(),
		[
			top,
			"│jane doe               │",
			"│R =========o========= F│",
			"│B      P      S       N│",
			bottom,
		]
	);
	ui.app.shared.state = State::Playing;
	ui.draw();
	assert_eq!(ui.rows()[3], "│B      H      S       N│");

	// These settings hold an empty marker. It draws nothing and adds no
	// space, with a track and with none.
	ui.app.shared.silent = true;
	ui.draw();
	assert_eq!(ui.rows()[1], "│jane doe               │");
	ui.app.shared.track = None;
	ui.draw();
	assert_eq!(ui.rows()[1], "│now playing            │");
}

#[test]
fn playback_keys() {
	use KeyCode::{Char, Left, Right};
	let (plain, shift) = (KeyModifiers::NONE, KeyModifiers::SHIFT);
	let keys = [
		(Char(' '), plain, Command::Play),
		(Char('s'), plain, Command::Stop),
		(Char('h'), plain, Command::Rewind),
		(Left, plain, Command::Rewind),
		(Char('l'), plain, Command::Forward),
		(Right, plain, Command::Forward),
		(Char('n'), plain, Command::Next),
		(Char('p'), plain, Command::Previous),
		(Char('+'), plain, Command::VolumeUp),
		(Char('+'), shift, Command::VolumeUp),
		(Char('='), plain, Command::VolumeUp),
		(Char('-'), plain, Command::VolumeDown),
	];

	// The test holds the far end of the app's player handle. The queue is
	// the fixture, which has no tag.
	let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/quiet.mp3");
	let mut ui = Ui::new(25, 5, quiet());
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![fixture.into()]);
	let sent = || sent.try_iter().collect::<Vec<_>>();
	assert_eq!(sent(), [Command::Load(vec![fixture.into()])]);

	// With the now-playing pane focused in normal mode, each key sends its
	// command.
	for (code, modifiers, command) in &keys {
		ui.press(*code, *modifiers);
		assert_eq!(sent(), std::slice::from_ref(command), "{code:?}");
	}

	// With another screen focused, none of them sends anything. The leader
	// and `n` or `p` still step through the screens.
	ui.leader('n');
	for (code, modifiers, _) in &keys {
		ui.press(*code, *modifiers);
	}
	ui.leader('p');
	assert_eq!(sent(), []);

	// Nor do they in focus, resize, and move mode.
	for mode in ['f', 'r', 'm'] {
		ui.leader(mode);
		for (code, modifiers, _) in &keys {
			ui.press(*code, *modifiers);
		}
		ui.code(KeyCode::Esc);
	}
	assert_eq!(sent(), []);
	assert_eq!(ui.rows()[1], "│now playing            │");

	// A player event changes what the next frame shows. The current
	// track's tags are read when the player names it.
	let hear = |ui: &mut Ui, event| {
		ui.app.update(Event::Player(event), ui.now);
		ui.draw();
	};
	hear(&mut ui, player::Event::Track(0));
	assert_eq!(
		ui.rows()[1..4],
		[
			"│quiet.mp3              │",
			"│<< |---------------- >>│",
			"│|<     >      []     >|│",
		]
	);
	hear(&mut ui, player::Event::Error("no sound".into()));
	assert_eq!(ui.rows()[1], "│quiet.mp3              │");
	// An error never takes line 1. Once a track plays, Space pauses.
	hear(&mut ui, player::Event::State(State::Playing));
	assert_eq!(ui.rows()[1], "│quiet.mp3              │");
	assert_eq!(ui.rows()[3], "│|<     ||     []     >|│");
	ui.key(' ');
	assert_eq!(sent(), [Command::Pause]);
	// The fixture is one second long, so this is past its end.
	hear(&mut ui, player::Event::Position(Duration::from_secs(2)));
	assert_eq!(ui.rows()[2], "│<< ----------------| >>│");

	// The player says it has no sound device. The marker starts line 1
	// from then on, and a track that starts playing doesn't take it away.
	hear(&mut ui, player::Event::NoDevice);
	assert_eq!(ui.rows()[1], "│[no sound] quiet.mp3   │");
	hear(&mut ui, player::Event::State(State::Playing));
	assert_eq!(ui.rows()[1], "│[no sound] quiet.mp3   │");
}

#[test]
fn media_config() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("media_config");
	fs::create_dir_all(&dir).unwrap();
	let glyphs = |s: &config::Symbols| {
		[
			&s.previous,
			&s.rewind,
			&s.play,
			&s.pause,
			&s.stop,
			&s.forward,
			&s.next,
			&s.head,
			&s.track,
		]
		.map(String::clone)
	};

	// With no file, each new key takes its default.
	let missing = dir.join("missing.toml");
	let _ = fs::remove_file(&missing);
	let defaults = config::read(&missing, false).unwrap();
	assert_eq!(defaults.library.path, None);
	assert_eq!(
		(defaults.colors.artist, defaults.colors.title),
		(Color::Reset, Color::Reset)
	);
	assert_eq!(
		glyphs(&defaults.symbols),
		["|<", "<<", ">", "||", "[]", ">>", ">|", "|", "-"]
	);
	assert_eq!(defaults.symbols.silent, "[no sound]");

	// A file sets each one.
	let file = dir.join("settings.toml");
	fs::write(
		&file,
		r##"
[library]
path = "/music"

[colors]
artist = "#102030"
title = "light-red"

[symbols]
previous = "a"
rewind = "b"
play = "c"
pause = "d"
stop = "e"
forward = "f"
next = "g"
head = "h"
track = "i"
silent = "j"
"##,
	)
	.unwrap();
	let set = config::read(&file, true).unwrap();
	assert_eq!(set.library.path.as_deref(), Some(Path::new("/music")));
	assert_eq!(
		(set.colors.artist, set.colors.title),
		(Color::Rgb(0x10, 0x20, 0x30), Color::LightRed)
	);
	assert_eq!(
		glyphs(&set.symbols),
		["a", "b", "c", "d", "e", "f", "g", "h", "i"]
	);
	assert_eq!(set.symbols.silent, "j");

	// An unknown key under each of these tables is still an error.
	for (text, key) in [
		("[symbols]\npawse = \"x\"\n", "pawse"),
		("[library]\npaths = \"/music\"\n", "paths"),
		("[alert]\nerror_sec = 3\n", "error_sec"),
	] {
		fs::write(&file, text).unwrap();
		let error = config::read(&file, true).unwrap_err().to_string();
		assert!(error.contains("line 2") && error.contains(key), "{error}");
	}
}

#[test]
fn library_home() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("library_home");
	let _ = fs::remove_dir_all(&dir);
	// Three home folders of the test's own. One holds a `Music` folder, one
	// holds nothing, and in one `Music` is a file.
	let [home, bare, file] = ["home", "bare", "file"].map(|name| dir.join(name));
	fs::create_dir_all(home.join("Music")).unwrap();
	fs::create_dir_all(&bare).unwrap();
	fs::create_dir_all(&file).unwrap();
	fs::write(file.join("Music"), "").unwrap();

	// `path` and `playlists` after the settling step, each as its exact text,
	// so a separator left at the end of one would show.
	let settle = |path: Option<&str>, playlists: Option<&str>, home: Option<&Path>| {
		let library = config::Library {
			path: path.map(PathBuf::from),
			playlists: playlists.map(PathBuf::from),
			defaulted: false,
		};
		let settings = Settings {
			library,
			..Settings::default()
		};
		let library = config::settle(settings, home).library;
		[library.path, library.playlists].map(|path| path.map(PathBuf::into_os_string))
	};
	let at = |path: &Path| Some(path.as_os_str().to_owned());
	// Both keys written the same way, and both expected as `want`.
	let both = |text: &str, home: Option<&Path>, want: &Path| {
		assert_eq!(settle(Some(text), Some(text), home), [at(want), at(want)]);
	};

	// An unset `path` is the home folder's `Music` when that is a folder, and
	// an unset `playlists` stays unset.
	assert_eq!(
		settle(None, None, Some(&home)),
		[at(&home.join("Music")), None]
	);
	// It stays unset with no `Music` in the home folder, with a file of that
	// name, and with no home folder.
	for home in [Some(&*bare), Some(&*file), None] {
		assert_eq!(settle(None, None, home), [None, None], "{home:?}");
	}

	// A `~` is the home folder, and `~/x` is `x` under it, in both keys.
	both("~", Some(&bare), &bare);
	both("~/x", Some(&bare), &bare.join("x"));

	// `~name`, a `~` that isn't the first part, and an absolute path stay as
	// written. The home folder here holds a `Music`, and the written `path`
	// still wins over it.
	let audio = dir.join("audio");
	for text in ["~name/x", "x/~", audio.to_str().unwrap()] {
		both(text, Some(&home), Path::new(text));
	}

	// With no home folder, or one that is not an absolute path, a `~` stays
	// as written.
	for home in [None, Some(Path::new("home"))] {
		both("~/x", home, Path::new("~/x"));
	}

	// A `\` separates the parts of a path on Windows only, so `~\x` expands
	// there and stays as written on macOS and Linux.
	let want = match cfg!(windows) {
		true => bare.join("x"),
		false => PathBuf::from(r"~\x"),
	};
	both(r"~\x", Some(&bare), &want);
}

#[test]
fn relative_home() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("relative_home");
	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(dir.join("Music")).unwrap();
	// The same folder by a path relative to the working folder: up from
	// there to the last folder the two paths share, and down from it. On
	// Windows that needs both on one drive.
	let cwd = std::env::current_dir().unwrap();
	let same = |(a, b): &(Component, Component)| a == b;
	let shared = cwd.components().zip(dir.components()).take_while(same);
	let shared = shared.count();
	let up = cwd.components().skip(shared).map(|_| Component::ParentDir);
	let home: PathBuf = up.chain(dir.components().skip(shared)).collect();
	// The relative path finds the `Music` folder too, so only the rule
	// under test stands between that folder and the default.
	assert!(
		home.is_relative() && home.join("Music").is_dir(),
		"{home:?}"
	);

	let settle = |home: &Path| config::settle(Settings::default(), Some(home)).library;
	// A home folder that is not an absolute path gives no default library.
	assert_eq!(settle(&home), config::Library::default());
	// By its absolute path the same folder gives one, marked as the default.
	let library = settle(&dir);
	assert_eq!(library.path, Some(dir.join("Music")));
	assert!(library.defaulted);

	// No key sets that mark, so a settings file can't pass a written path
	// off as the default.
	let file = dir.join("settings.toml");
	fs::write(&file, "[library]\ndefaulted = true\n").unwrap();
	let error = config::read(&file, true).unwrap_err().to_string();
	assert!(error.contains("defaulted"), "{error}");
}

/// A system error's reason as the start-up alert gives it, without the
/// number that `io::Error` puts after it and without the period Windows
/// ends its text with.
fn reason(error: &std::io::Error) -> String {
	let code = format!(" (os error {})", error.raw_os_error().unwrap());
	let text = error.to_string();
	let text = text.strip_suffix(&code).unwrap();
	text.strip_suffix('.').unwrap_or(text).into()
}

// File modes are Unix's, and root reads past them, so this needs Unix and a
// user who isn't root.
#[cfg(unix)]
#[test]
fn default_alert() {
	use std::os::unix::fs::PermissionsExt;
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("default_alert");
	let _ = fs::remove_dir_all(&dir);
	let music = dir.join("home/Music");
	fs::create_dir_all(&music).unwrap();
	let mode = |mode| fs::set_permissions(&music, fs::Permissions::from_mode(mode)).unwrap();
	mode(0o000);
	let Err(denied) = fs::read_dir(&music) else {
		mode(0o755);
		return;
	};

	// The settings name no library, so the settling step takes the home
	// folder's `Music`, which can't be read.
	let settings = Settings {
		alert: Alert {
			duration_ms: 0,
			..Alert::default()
		},
		library: config::Library {
			playlists: Some(dir.join("lists")),
			..config::Library::default()
		},
		..quiet()
	};
	let settings = config::settle(settings, Some(&dir.join("home")));
	// The alert gives the system's reason without its error number, and then
	// the folder with the home folder written as `~`. The frame is wide
	// enough to hold it all.
	let text = format!("{}: ~/Music", reason(&denied));
	let mut ui = Ui::new(text.chars().count() as u16 + 8, 9, settings);
	// `app::run` hands the app the home folder that `config::load` settles
	// the settings against.
	ui.app.home = Some(dir.join("home"));
	// `main` hands `pick` the library folder and whether it is the default,
	// and hands what comes back to `app::run`, which makes this call to
	// `scan` before it starts the player.
	let library = &ui.app.settings.library;
	let picked = vibez::model::pick(&[], None, library.path.as_deref(), library.defaulted);
	// The mode goes back before anything can fail, so the next run can
	// clear the folder.
	mode(0o755);
	let (queue, library, fault) = picked.unwrap();
	let listed = ui.app.scan(library, fault, ui.now);
	ui.draw();

	// vibez starts with nothing queued and no library, and says why once.
	assert_eq!(
		(queue, listed, &ui.app.shared.library),
		(vec![], vec![], &None)
	);
	assert_eq!(alerted(&ui), text);
	assert!(!alerted(&ui).starts_with(&music.display().to_string()));
	ui.wait(3000);
	assert_eq!(alerted(&ui), "");
}

#[test]
fn playlist_alert() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("playlist_alert");
	let _ = fs::remove_dir_all(&dir);
	let home = dir.join("home");
	fs::create_dir_all(&home).unwrap();
	// A file sits where the playlist folder goes, so no system can list it.
	let lists = home.join("lists");
	fs::write(&lists, "").unwrap();
	let why = reason(&fs::read_dir(&lists).unwrap_err());
	let whole = format!("{why}: {}", lists.display());
	let settings = Settings {
		alert: Alert {
			duration_ms: 0,
			..Alert::default()
		},
		library: config::Library {
			playlists: Some(lists.clone()),
			..config::Library::default()
		},
		..quiet()
	};
	// The alert of a start with `home` as the home folder. The frame is wide
	// enough to hold the folder's whole path.
	let alert = |home: &Path| {
		let mut ui = Ui::new(whole.chars().count() as u16 + 8, 9, settings.clone());
		ui.app.home = Some(home.into());
		ui.app.scan(None, None, ui.now);
		ui.draw();
		alerted(&ui)
	};

	// The alert gives the system's reason without its error number, and then
	// the folder with the home folder written as `~`.
	let short = Path::new("~").join("lists");
	assert_eq!(alert(&home), format!("{why}: {}", short.display()));
	// A folder outside the home folder keeps its whole path.
	assert_eq!(alert(&dir.join("other")), whole);
}

/// A fresh folder of one test's own, as its music folder and its playlist
/// folder. Each playlist is written with the paths of its tracks in the
/// music folder. The playlist folder exists only once a playlist does.
fn folders(test: &str, playlists: &[(&str, &[&str])]) -> (PathBuf, PathBuf) {
	// The path takes the form vibez writes one in, and that form folds a
	// `//` in the target folder's path.
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join(test);
	let _ = fs::remove_dir_all(&dir);
	let (music, lists) = (dir.join("music"), dir.join("lists"));
	fs::create_dir_all(&music).unwrap();
	for (name, tracks) in playlists {
		let line = |track: &&str| format!("{}\n", music.join(track).display());
		fs::create_dir_all(&lists).unwrap();
		let text: String = tracks.iter().map(line).collect();
		fs::write(lists.join(format!("{name}.m3u8")), text).unwrap();
	}
	(music, lists)
}

/// A pane on the playlist browser, and the paths the tag worker would get.
/// The library's files come from `model::pick`, and the playlist folder is
/// read through the call `app::run` makes.
fn browsing(width: u16, height: u16, settings: Settings) -> (Ui, Vec<PathBuf>) {
	let mut ui = Ui::new(width, height, settings);
	// `main` gets the library's files from `pick` and hands them on.
	let library = ui.app.settings.library.path.as_deref();
	let (_, library, _) = vibez::model::pick(&[], None, library, false).unwrap();
	let listed = ui.app.scan(library, None, ui.now);
	ui.leader('n');
	ui.leader('n');
	(ui, listed)
}

/// What the tag worker sends when it has read one file.
fn tags(ui: &mut Ui, path: &Path, title: &str, artist: &str) {
	let track = Track {
		path: path.into(),
		title: title.into(),
		artist: Some(artist.into()),
		..Track::default()
	};
	ui.app.update(Event::Tags(track), ui.now);
	ui.draw();
}

#[test]
fn browser() {
	let (music, lists) = folders(
		"browser",
		&[("loud", &["a.mp3", "b.mp3", "c.mp3"]), ("soft", &[])],
	);
	// Only the first two files exist, so only they are in the library.
	let [a, b, c] = ["a.mp3", "b.mp3", "c.mp3"].map(|name| music.join(name));
	fs::write(&a, "").unwrap();
	fs::write(&b, "").unwrap();
	let colors = Colors {
		list_bar: Color::Red,
		list_bar_selected: Color::Green,
		list_selected_bg: Color::Blue,
		list_muted: Color::Yellow,
		list_accent: Color::Magenta,
		..Colors::default()
	};
	let (mut ui, listed) = browsing(
		31,
		9,
		Settings {
			colors,
			library: config::Library {
				path: Some(music.clone()),
				playlists: Some(lists),
				defaulted: false,
			},
			..quiet()
		},
	);
	// The tag worker gets each listed path once.
	assert_eq!(listed, [a.clone(), b.clone(), c.clone()]);
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![]);
	let sent = || sent.try_iter().collect::<Vec<_>>();
	assert_eq!(sent(), [Command::Load(vec![])]);
	let page = |ui: &Ui, lines: [&str; 7]| {
		let rows = ui.rows();
		for (line, row) in lines.iter().zip(&rows[1..]) {
			assert_eq!(*row, format!("│{line:29}│"));
		}
	};
	let cell = |ui: &Ui, x: u16, y: u16| {
		let buf = ui.buffer();
		(buf[(x, y)].fg, buf[(x, y)].modifier)
	};
	let plain = Modifier::empty();

	// The top page: the header, a blank row, the library, and then each
	// playlist by name. A row is the bar, the list marker, the name, and
	// the track count.
	let top = [
		"playlists · 3",
		"",
		"┃ ▶ library · 2",
		"┃ ▶ loud · 3",
		"┃ ▶ soft · 0",
		"",
		"",
	];
	page(&ui, top);
	// The selected row has its own bar color and background, and its name
	// is bold in the terminal's own color.
	assert_eq!(cell(&ui, 1, 3), (Color::Green, plain));
	assert_eq!(cell(&ui, 3, 3), (Color::Red, plain));
	assert_eq!(cell(&ui, 5, 3), (Color::Reset, Modifier::BOLD));
	assert_eq!(cell(&ui, 13, 3), (Color::Red, plain));
	assert_eq!(cell(&ui, 15, 3), (Color::Yellow, Modifier::DIM));
	for x in 1..=29 {
		assert_eq!(ui.bg(x, 3), Color::Blue, "selected cell {x}");
	}
	// Any other row is muted.
	assert_eq!(cell(&ui, 1, 4), (Color::Red, plain));
	assert_eq!(cell(&ui, 5, 4), (Color::Yellow, plain));
	assert_eq!(ui.bg(1, 4), Color::Reset);

	// Enter opens the list under the cursor. A track shows its file name
	// until its tags arrive, and then its title and its artist.
	ui.key('j');
	assert_eq!((ui.fg(1, 3), ui.fg(1, 4)), (Color::Red, Color::Green));
	ui.code(KeyCode::Enter);
	page(
		&ui,
		["‹ loud  Esc", "", "┃ a.mp3", "┃ b.mp3", "┃ c.mp3", "", ""],
	);
	tags(&mut ui, &b, "jane doe", "converge");
	assert_eq!(ui.rows()[3], format!("│{:29}│", "┃ a.mp3"));
	assert_eq!(ui.rows()[4], format!("│{:29}│", "┃ jane doe · converge"));
	assert_eq!(cell(&ui, 12, 4), (Color::Red, plain));
	assert_eq!(cell(&ui, 14, 4), (Color::Yellow, Modifier::DIM));

	// Enter on a track makes the whole list the queue and jumps to the
	// track.
	ui.key('j');
	ui.key('j');
	ui.code(KeyCode::Enter);
	assert_eq!(
		sent(),
		[
			Command::Load(vec![a.clone(), b.clone(), c.clone()]),
			Command::Jump(2)
		]
	);
	// The current track's row has the playing marker. It is dim until the
	// track plays, and then bold in the accent color.
	let hear = |ui: &mut Ui, event| {
		ui.app.update(Event::Player(event), ui.now);
		ui.draw();
	};
	hear(&mut ui, player::Event::Track(2));
	assert_eq!(ui.rows()[5], format!("│{:29}│", "┃ ● c.mp3"));
	assert_eq!(cell(&ui, 3, 5), (Color::Reset, Modifier::DIM));
	hear(&mut ui, player::Event::State(State::Playing));
	assert_eq!(cell(&ui, 3, 5), (Color::Magenta, Modifier::BOLD));

	// Esc goes back, and the cursor is where it was. `l` opens and `h`
	// goes back too. The library's rows have the tags that arrived.
	ui.code(KeyCode::Esc);
	page(&ui, top);
	assert_eq!((ui.fg(1, 3), ui.fg(1, 4)), (Color::Red, Color::Green));
	ui.key('k');
	ui.key('l');
	page(
		&ui,
		[
			"‹ library  Esc",
			"",
			"┃ a.mp3",
			"┃ jane doe · converge",
			"",
			"",
			"",
		],
	);
	ui.key('h');
	page(&ui, top);
	assert_eq!((ui.fg(1, 3), ui.fg(1, 4)), (Color::Green, Color::Red));

	// A subtitle too long for the row is cut and ends in the ellipsis. In
	// a narrower pane the title is cut, and the subtitle has no room.
	tags(
		&mut ui,
		&a,
		"the saddest day",
		"converge with a long name here",
	);
	ui.key('l');
	assert_eq!(
		ui.rows()[3],
		format!("│{:29}│", "┃ the saddest day · converg…")
	);
	ui.resize(16, 9);
	assert_eq!(ui.rows()[3], "│┃ the saddest…│");
}

#[test]
fn browser_scroll() {
	let names: Vec<String> = (1..=12).map(|n| format!("{n:02}.mp3")).collect();
	let tracks: Vec<&str> = names.iter().map(String::as_str).collect();
	let (_, lists) = folders("browser_scroll", &[("long", &tracks)]);
	let (mut ui, _) = browsing(
		20,
		9,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists),
				defaulted: false,
			},
			list: config::List { scrolloff: 1 },
			..quiet()
		},
	);
	ui.code(KeyCode::Enter);

	// Twelve tracks in five rows. The list gives its last column to the
	// scrollbar. The thumb is 5 * 5 / 12 rows, rounded up to three.
	assert_eq!(
		ui.rows(),
		[
			"┌──────────────────┐",
			"│‹ long  Esc       │",
			"│                  │",
			"│┃ 01.mp3         ▎│",
			"│┃ 02.mp3         ▎│",
			"│┃ 03.mp3         ▎│",
			"│┃ 04.mp3         ▏│",
			"│┃ 05.mp3         ▏│",
			"└──────────────────┘",
		]
	);
	// The thumb is muted, and the track has the bar's color.
	assert_eq!((ui.fg(18, 3), ui.fg(18, 7)), (Color::Gray, Color::DarkGray));

	// The first shown track, the scrollbar's five cells, and the row the
	// cursor is on.
	let seen = |ui: &Ui| {
		let rows = ui.rows();
		let first: String = rows[3].chars().skip(3).take(2).collect();
		let bar: String = rows[3..8].iter().flat_map(|r| r.chars().nth(18)).collect();
		let cursor = (3..8).find(|y| ui.fg(1, *y) == Color::Cyan);
		(first, bar, cursor)
	};
	let is = |first: &str, bar: &str, cursor| (first.to_owned(), bar.to_owned(), Some(cursor));
	let shift = |ui: &mut Ui, key| ui.press(KeyCode::Char(key), KeyModifiers::SHIFT);

	// With a scrolloff of 1 the cursor moves freely down to the fourth row.
	// One step more and the window follows it, a row at a time.
	for _ in 0..3 {
		ui.key('j');
	}
	assert_eq!(seen(&ui), is("01", "▎▎▎▏▏", 6));
	ui.key('j');
	assert_eq!(seen(&ui), is("02", "▎▎▎▏▏", 6));
	ui.key('j');
	assert_eq!(seen(&ui), is("03", "▏▎▎▎▏", 6));
	// On the way back up the window stays until the cursor is one row from
	// its top.
	ui.key('k');
	ui.key('k');
	assert_eq!(seen(&ui), is("03", "▏▎▎▎▏", 4));
	ui.key('k');
	assert_eq!(seen(&ui), is("02", "▎▎▎▏▏", 4));
	// The ends, and a page each way.
	shift(&mut ui, 'G');
	assert_eq!(seen(&ui), is("08", "▏▏▎▎▎", 7));
	ui.key('g');
	assert_eq!(seen(&ui), is("01", "▎▎▎▏▏", 3));
	ui.code(KeyCode::PageDown);
	assert_eq!(seen(&ui), is("03", "▏▎▎▎▏", 6));
	ui.code(KeyCode::PageUp);
	assert_eq!(seen(&ui), is("01", "▎▎▎▏▏", 3));

	// A list that fits has no scrollbar, and its rows keep the column.
	ui.resize(20, 16);
	let rows = ui.rows();
	for (name, row) in names.iter().zip(&rows[3..]) {
		assert_eq!(*row, format!("│┃ {name:16}│"));
	}
}

#[test]
fn browser_find() {
	let names = ["jade.mp3", "dune.mp3", "jane.mp3", "raja.mp3"];
	let (music, lists) = folders("browser_find", &[("mix", &names)]);
	let queue = names.map(|name| music.join(name)).to_vec();
	let (mut ui, _) = browsing(
		31,
		9,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists),
				defaulted: false,
			},
			..quiet()
		},
	);
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![]);
	let sent = || sent.try_iter().collect::<Vec<_>>();
	assert_eq!(sent(), [Command::Load(vec![])]);
	let page = |ui: &Ui, lines: [&str; 7]| {
		let rows = ui.rows();
		for (line, row) in lines.iter().zip(&rows[1..]) {
			assert_eq!(*row, format!("│{line:29}│"));
		}
	};
	let all = ["┃ jade.mp3", "┃ dune.mp3", "┃ jane.mp3", "┃ raja.mp3"];
	let typed = |ui: &mut Ui, text: &str| text.chars().for_each(|c| ui.key(c));
	ui.code(KeyCode::Enter);

	// `/` starts a find in the header line. The counts are the rows found
	// and the rows in the list.
	ui.key('/');
	page(
		&ui,
		["find:   4 of 4", "", all[0], all[1], all[2], all[3], ""],
	);
	// `j` and `a` are browser keys, and here they are text. The cursor
	// stays, and nothing opens.
	typed(&mut ui, "ja");
	page(
		&ui,
		["find: ja  3 of 4", "", all[0], all[2], all[3], "", ""],
	);
	assert_eq!(ui.fg(1, 3), Color::Cyan);

	// Enter keeps the find, and the keys are browser keys again. A track
	// picked under a find plays from the whole list, at its place in it.
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[1], format!("│{:29}│", "find: ja  3 of 4  Esc"));
	ui.key('j');
	assert_eq!(ui.fg(1, 4), Color::Cyan);
	ui.code(KeyCode::Enter);
	assert_eq!(sent(), [Command::Load(queue), Command::Jump(2)]);

	// Esc clears the find. The cursor stays on its track.
	ui.code(KeyCode::Esc);
	page(&ui, ["‹ mix  Esc", "", all[0], all[1], all[2], all[3], ""]);
	assert_eq!(ui.fg(1, 5), Color::Cyan);

	// A find with no rows says so. Esc while typing clears it too.
	ui.key('/');
	ui.key('z');
	page(&ui, ["find: z  0 of 4", "", "no matches", "", "", "", ""]);
	ui.code(KeyCode::Backspace);
	page(
		&ui,
		["find:   4 of 4", "", all[0], all[1], all[2], all[3], ""],
	);
	ui.code(KeyCode::Esc);
	assert_eq!(ui.rows()[1], format!("│{:29}│", "‹ mix  Esc"));

	// A find reads a track's artist and title in any letter case, and its
	// file name as well. The cursor goes to the first row found.
	tags(&mut ui, &music.join("dune.mp3"), "arrakis", "Converge");
	ui.key('/');
	typed(&mut ui, "conv");
	page(
		&ui,
		[
			"find: conv  1 of 4",
			"",
			"┃ arrakis · Converge",
			"",
			"",
			"",
			"",
		],
	);
	assert_eq!(ui.fg(1, 3), Color::Cyan);
	ui.code(KeyCode::Esc);
	ui.key('/');
	typed(&mut ui, "dune");
	assert_eq!(ui.rows()[1], format!("│{:29}│", "find: dune  1 of 4"));
	assert_eq!(ui.rows()[3], format!("│{:29}│", "┃ arrakis · Converge"));

	// Windows reports a character typed with AltGr as one typed with ctrl
	// and alt both held, so it is text. With one of the two held it isn't.
	ui.code(KeyCode::Esc);
	ui.key('/');
	ui.press(
		KeyCode::Char('@'),
		KeyModifiers::CONTROL | KeyModifiers::ALT,
	);
	ui.press(KeyCode::Char('x'), KeyModifiers::CONTROL);
	ui.press(KeyCode::Char('x'), KeyModifiers::ALT);
	assert_eq!(ui.rows()[1], format!("│{:29}│", "find: @  0 of 4"));
}

#[test]
fn browser_edit() {
	let (music, lists) = folders("browser_edit", &[]);
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| music.join(name));
	fs::write(&a, "").unwrap();
	fs::write(&b, "").unwrap();
	let line = |path: &Path| format!("{}\n", path.display());
	let path = |name: &str| lists.join(format!("{name}.m3u8"));
	let file = |name: &str| fs::read_to_string(path(name)).ok();
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: Some(music.clone()),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	// Two browser panes. The right one has the focus, and the left one
	// stays on the top page.
	ui.leader('v');
	let row = |left: &str, right: &str| format!("│{left:29}│{right:29}│");
	let shows = |ui: &Ui, lines: [(&str, &str); 5]| {
		let rows = ui.rows();
		for ((left, right), found) in lines.iter().zip(&rows[1..]) {
			assert_eq!(*found, row(left, right));
		}
	};
	let typed = |ui: &mut Ui, text: &str| text.chars().for_each(|c| ui.key(c));
	let shift = |ui: &mut Ui, key| ui.press(KeyCode::Char(key), KeyModifiers::SHIFT);
	let none = ("", "");
	let library = ("┃ ▶ library · 2", "┃ ▶ library · 2");
	shows(
		&ui,
		[
			("playlists · 1", "playlists · 1"),
			none,
			library,
			none,
			none,
		],
	);
	assert!(!lists.exists());

	// `n` names a new, empty list in the header line. Enter writes its
	// file at once. Both panes show it, and the cursor goes to it.
	ui.key('n');
	typed(&mut ui, "mix");
	assert_eq!(ui.rows()[1], row("playlists · 1", "name: mix▏"));
	ui.code(KeyCode::Enter);
	assert_eq!(file("mix").as_deref(), Some(""));
	let mix = ("┃ ▶ mix · 0", "┃ ▶ mix · 0");
	shows(
		&ui,
		[("playlists · 2", "playlists · 2"), none, library, mix, none],
	);
	assert_eq!((ui.fg(1, 3), ui.fg(31, 4)), (Color::Cyan, Color::Cyan));

	// A name that is taken raises the error alert. Nothing changes, and
	// the name stays in the header line.
	ui.key('n');
	typed(&mut ui, "mix");
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[1], row("playlists · 2", "name: mix▏"));
	assert!(ui.rows()[7].contains(r#"already exists: "mix""#));
	ui.code(KeyCode::Esc);
	ui.wait(3000);
	shows(
		&ui,
		[("playlists · 2", "playlists · 2"), none, library, mix, none],
	);

	// `r` renames. The name starts as the list's own, and the keys edit it
	// at the cursor.
	ui.key('r');
	assert_eq!(ui.rows()[1], row("playlists · 2", "name: mix▏"));
	ui.code(KeyCode::Left);
	assert_eq!(ui.rows()[1], row("playlists · 2", "name: mi▏x"));
	ui.code(KeyCode::Backspace);
	ui.key('a');
	assert_eq!(ui.rows()[1], row("playlists · 2", "name: ma▏x"));
	ui.code(KeyCode::Enter);
	assert_eq!((file("mix"), file("max").as_deref()), (None, Some("")));
	shows(
		&ui,
		[
			("playlists · 2", "playlists · 2"),
			none,
			library,
			("┃ ▶ max · 0", "┃ ▶ max · 0"),
			none,
		],
	);
	assert_eq!(ui.fg(31, 4), Color::Cyan);

	// The library is read-only. `r` and `d` do nothing on its row.
	ui.key('k');
	ui.key('r');
	ui.key('d');
	assert_eq!(ui.rows()[1], row("playlists · 2", "playlists · 2"));

	// `a` on a track opens the pick page, and Enter adds the track to the
	// end of the picked list.
	ui.code(KeyCode::Enter);
	ui.key('j');
	ui.key('a');
	shows(
		&ui,
		[
			("playlists · 2", "‹ add to  Esc"),
			none,
			("┃ ▶ library · 2", "┃ ▶ max · 0"),
			("┃ ▶ max · 0", ""),
			none,
		],
	);
	ui.code(KeyCode::Enter);
	assert_eq!(file("max"), Some(line(&b)));
	// `n` on the pick page names a new list that starts with the track.
	ui.key('a');
	ui.key('n');
	typed(&mut ui, "zed");
	ui.code(KeyCode::Enter);
	assert_eq!(file("zed"), Some(line(&b)));
	let inside = [
		("playlists · 3", "‹ library  Esc"),
		none,
		("┃ ▶ library · 2", "┃ a.mp3"),
		("┃ ▶ max · 1", "┃ b.mp3"),
		("┃ ▶ zed · 1", ""),
	];
	shows(&ui, inside);
	// Inside the library `d`, `J`, and `K` do nothing.
	ui.key('d');
	shift(&mut ui, 'J');
	ui.key('k');
	shift(&mut ui, 'K');
	shows(&ui, inside);
	ui.key('a');
	ui.code(KeyCode::Enter);
	assert_eq!(file("max"), Some(line(&b) + &line(&a)));

	// `J` and `K` move a track down and up in a playlist, and the cursor
	// follows it.
	ui.code(KeyCode::Esc);
	ui.key('j');
	ui.code(KeyCode::Enter);
	let tracks = |ui: &Ui| [ui.rows()[3].clone(), ui.rows()[4].clone()];
	let max = |count: u8, first: &str, second: &str| {
		[
			row(&format!("┃ ▶ library · {count}"), first),
			row(&format!("┃ ▶ max · {count}"), second),
		]
	};
	assert_eq!(ui.rows()[1], row("playlists · 3", "‹ max  Esc"));
	assert_eq!(tracks(&ui), max(2, "┃ b.mp3", "┃ a.mp3"));
	shift(&mut ui, 'J');
	assert_eq!(file("max"), Some(line(&a) + &line(&b)));
	assert_eq!(tracks(&ui), max(2, "┃ a.mp3", "┃ b.mp3"));
	assert_eq!(ui.fg(31, 4), Color::Cyan);
	shift(&mut ui, 'K');
	assert_eq!(file("max"), Some(line(&b) + &line(&a)));
	assert_eq!(ui.fg(31, 3), Color::Cyan);

	// `d` removes the track under the cursor and asks nothing.
	ui.key('d');
	assert_eq!(file("max"), Some(line(&a)));
	let one = [row("┃ ▶ library · 2", "┃ a.mp3"), row("┃ ▶ max · 1", "")];
	assert_eq!(tracks(&ui), one);

	// A change is made in the list as its file holds it now. Here a track
	// is added behind vibez, as `--add` does it, and the next change keeps
	// that track. Both panes then show the file's list.
	fs::write(path("max"), line(&a) + &line(&b)).unwrap();
	ui.key('d');
	assert_eq!(file("max"), Some(line(&b)));
	let other = [row("┃ ▶ library · 2", "┃ b.mp3"), row("┃ ▶ max · 1", "")];
	assert_eq!(tracks(&ui), other);
	// When the row no longer holds the track the browser showed there,
	// nothing is written. The alert says the list changed, and both panes
	// show the file's list.
	fs::write(path("max"), line(&a) + &line(&b)).unwrap();
	ui.key('d');
	assert!(ui.rows()[7].contains("the list changed outside vibez"));
	assert_eq!(file("max"), Some(line(&a) + &line(&b)));
	assert_eq!(tracks(&ui), max(2, "┃ a.mp3", "┃ b.mp3"));
	ui.wait(3000);
	ui.key('j');
	ui.key('d');
	assert_eq!((file("max"), tracks(&ui)), (Some(line(&a)), one.clone()));

	// A write that fails raises the error alert and changes nothing. Here
	// the file went away behind vibez.
	fs::remove_file(path("max")).unwrap();
	ui.key('d');
	assert!(ui.rows()[7].contains(r#"no playlist named "max""#));
	assert_eq!(tracks(&ui), one);
	assert_eq!(file("max"), None);
	fs::write(path("max"), line(&a)).unwrap();
	ui.wait(3000);

	// On the top page `d` asks first. Any key but `y` takes the question
	// away, and `n` here doesn't name a new list.
	ui.leader('f');
	ui.key('h');
	ui.code(KeyCode::Esc);
	ui.key('j');
	ui.key('d');
	assert_eq!(ui.rows()[1], row("delete max? y/n", "‹ max  Esc"));
	ui.key('n');
	assert_eq!(ui.rows()[1], row("playlists · 3", "‹ max  Esc"));
	assert_eq!(file("max"), Some(line(&a)));
	// `y` deletes the file. The pane that had the list open goes back to
	// the top page.
	ui.key('d');
	ui.key('y');
	assert_eq!(file("max"), None);
	let zed = ("┃ ▶ zed · 1", "┃ ▶ zed · 1");
	shows(
		&ui,
		[("playlists · 2", "playlists · 2"), none, library, zed, none],
	);
}

#[test]
fn browser_faults() {
	let (music, lists) = folders("browser_faults", &[("mix", &["a.mp3", "b.mp3"])]);
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| music.join(name));
	let line = |path: &Path| format!("{}\n", path.display());
	let file = lists.join("mix.m3u8");
	let (mut ui, _) = browsing(
		31,
		9,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: None,
				playlists: Some(lists),
				defaulted: false,
			},
			..quiet()
		},
	);
	let row = |text: &str| format!("│{text:29}│");
	ui.code(KeyCode::Enter);
	assert_eq!(
		ui.rows()[1..5],
		["‹ mix  Esc", "", "┃ a.mp3", "┃ b.mp3"].map(row)
	);

	// A move that is refused leaves the cursor on its row. Here the list
	// changed behind vibez, so the first row no longer holds the track.
	fs::write(&file, line(&b) + &line(&a)).unwrap();
	ui.press(KeyCode::Char('J'), KeyModifiers::SHIFT);
	assert!(ui.rows()[7].contains("the list changed outside"));
	assert_eq!(ui.rows()[3..5], ["┃ b.mp3", "┃ a.mp3"].map(row));
	assert_eq!((ui.fg(1, 3), ui.fg(1, 4)), (Color::Cyan, Color::DarkGray));
	ui.wait(3000);

	// An add that fails leaves the pick page open. Here the file went away
	// behind vibez. Once it is back, the add lands and the page closes.
	ui.key('a');
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));
	fs::remove_file(&file).unwrap();
	ui.code(KeyCode::Enter);
	assert!(ui.rows()[7].contains(r#"no playlist named "mix""#));
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));
	fs::write(&file, line(&b) + &line(&a)).unwrap();
	ui.wait(3000);
	ui.code(KeyCode::Enter);
	assert_eq!(
		fs::read_to_string(&file).unwrap(),
		line(&b) + &line(&a) + &line(&b)
	);
	assert_eq!(ui.rows()[1], row("‹ mix  Esc"));

	// A name longer than the line scrolls, so the cursor stays on the line.
	// The line has 29 cells, and the label and the cursor take seven.
	ui.key('n');
	"abcdefghijklmnopqrstuvwxyz0123456789"
		.chars()
		.for_each(|c| ui.key(c));
	assert_eq!(ui.rows()[1], "│name: opqrstuvwxyz0123456789▏│");
	for _ in 0..3 {
		ui.code(KeyCode::Left);
	}
	assert_eq!(ui.rows()[1], "│name: lmnopqrstuvwxyz0123456▏│");
	ui.code(KeyCode::Esc);

	// Enter on a rename that changes nothing closes the input, and nothing
	// is asked, so there is no alert.
	ui.code(KeyCode::Esc);
	let top = ui.rows();
	assert_eq!(top[1..4], ["playlists · 1", "", "┃ ▶ mix · 3"].map(row));
	ui.key('r');
	assert_eq!(ui.rows()[1], row("name: mix▏"));
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows(), top);

	// The current track's tags come from the cache once the worker has read
	// them. No file is there to read, so only the cache holds this title.
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone()]);
	tags(&mut ui, &a, "jane doe", "converge");
	ui.app
		.update(Event::Player(player::Event::Track(0)), ui.now);
	let track = ui.app.shared.track.as_ref().unwrap();
	assert_eq!(
		(track.title.as_str(), track.artist.as_deref()),
		("jane doe", Some("converge"))
	);
}

#[test]
fn tag_refresh() {
	let (music, lists) = folders("tag_refresh", &[("mix", &["a.mp3"])]);
	let [a, b, c] = ["a.mp3", "b.mp3", "c.mp3"].map(|name| music.join(name));
	let line = |path: &Path| format!("{}\n", path.display());
	let file = lists.join("mix.m3u8");
	let mut ui = Ui::new(
		25,
		5,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists),
				defaulted: false,
			},
			..quiet()
		},
	);
	assert_eq!(ui.app.scan(None, None, ui.now), [&*a]);
	// The test holds the far end of the tag worker's channel, and reads the
	// paths `app` sent it.
	let (worker, asked) = mpsc::channel();
	ui.app.tag(worker);
	let asked = || asked.try_iter().collect::<Vec<PathBuf>>();
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone(), b.clone()]);
	tags(&mut ui, &a, "jane doe", "converge");
	assert!(asked().is_empty());

	// When the player names a track, now playing takes the cached tags at
	// once, and the worker is asked to read the file again.
	ui.app
		.update(Event::Player(player::Event::Track(0)), ui.now);
	ui.draw();
	assert_eq!(ui.rows()[1], "│converge jane doe      │");
	assert_eq!(asked(), [&*a]);
	// The worker's answer for the current track replaces what now playing
	// shows. An answer for another track doesn't.
	tags(&mut ui, &a, "fault lines", "converge");
	assert_eq!(ui.rows()[1], "│converge fault lines   │");
	tags(&mut ui, &b, "dark horse", "converge");
	assert_eq!(ui.rows()[1], "│converge fault lines   │");
	assert!(asked().is_empty());

	// A track that came into a list behind vibez has no tags. Opening the
	// list reads the file again, and the worker gets every row, `a` and then
	// `c`. The add reads the file again too, and the worker gets each path
	// the cache lacks and none that it holds, which is `c` once more.
	fs::write(&file, line(&a) + &line(&c)).unwrap();
	ui.leader('n');
	ui.leader('n');
	ui.code(KeyCode::Enter);
	ui.key('a');
	ui.code(KeyCode::Enter);
	assert_eq!(
		fs::read_to_string(&file).unwrap(),
		line(&a) + &line(&c) + &line(&a)
	);
	assert_eq!(asked(), [a, c.clone(), c]);
}

#[test]
fn browser_missing() {
	let (music, lists) = folders("browser_missing", &[("mix", &["a.mp3", "gone.mp3"])]);
	let [a, gone] = ["a.mp3", "gone.mp3"].map(|name| music.join(name));
	fs::write(&a, "").unwrap();
	// The one entry of `far` is relative, and its file is under the library
	// folder only. `stuck` holds a relative entry that names no file.
	let path = |name: &str| lists.join(format!("{name}.m3u8"));
	let file = |name: &str| fs::read_to_string(path(name)).ok();
	fs::write(path("far"), "a.mp3\n").unwrap();
	let stuck = format!("{}\nnowhere.mp3\n", a.display());
	fs::write(path("stuck"), &stuck).unwrap();
	let colors = Colors {
		list_selected_bg: Color::Blue,
		list_muted: Color::Yellow,
		list_missing: Color::Red,
		..Colors::default()
	};
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			colors,
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: Some(music.clone()),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![]);
	let sent = || sent.try_iter().collect::<Vec<_>>();
	assert_eq!(sent(), [Command::Load(vec![])]);
	let row = |text: &str| format!("│{text:59}│");
	let cell = |ui: &Ui, x: u16, y: u16| {
		let buf = ui.buffer();
		(buf[(x, y)].fg, buf[(x, y)].modifier)
	};
	let plain = Modifier::empty();
	assert_eq!(
		ui.rows()[1..7],
		[
			"playlists · 4",
			"",
			"┃ ▶ library · 1",
			"┃ ▶ far · 1",
			"┃ ▶ mix · 2",
			"┃ ▶ stuck · 2",
		]
		.map(row)
	);

	// The entry of `far` was found under the library folder, so the list
	// holds that path. The list isn't locked, and a change to it lands.
	let far = &ui.app.shared.playlists[0];
	assert_eq!((&*far.name, &far.tracks), ("far", &Ok(vec![a.clone()])));
	ui.key('j');
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[1..4], ["‹ far  Esc", "", "┃ a.mp3"].map(row));
	ui.key('d');
	assert_eq!(file("far").as_deref(), Some(""));
	assert_eq!(ui.rows()[3..8], ["(empty)", "", "", "", ""].map(row));

	// A track is muted until the worker says its file is missing. From then
	// on its label has the missing color, and a track with a file stays as
	// it was.
	let heard = |ui: &mut Ui, path: &Path, missing| {
		let track = Track {
			path: path.into(),
			title: path.file_name().unwrap().to_string_lossy().into(),
			missing,
			..Track::default()
		};
		ui.app.update(Event::Tags(track), ui.now);
		ui.draw();
	};
	ui.code(KeyCode::Esc);
	ui.key('j');
	ui.code(KeyCode::Enter);
	let mix = ["‹ mix  Esc", "", "┃ a.mp3", "┃ gone.mp3"].map(row);
	assert_eq!(ui.rows()[1..5], mix);
	assert_eq!(cell(&ui, 3, 4), (Color::Yellow, plain));
	heard(&mut ui, &a, false);
	heard(&mut ui, &gone, true);
	assert_eq!(ui.rows()[1..5], mix);
	assert_eq!(cell(&ui, 3, 3), (Color::Reset, Modifier::BOLD));
	for x in 3..=10 {
		assert_eq!(cell(&ui, x, 4), (Color::Red, plain), "label cell {x}");
	}
	// A selected row keeps the selection's background. A missing track's
	// label has the missing color there too, and isn't bold.
	ui.key('j');
	assert_eq!(cell(&ui, 3, 3), (Color::Yellow, plain));
	for x in 3..=10 {
		assert_eq!(cell(&ui, x, 4), (Color::Red, plain), "label cell {x}");
		assert_eq!(ui.bg(x, 4), Color::Blue, "selected cell {x}");
	}
	// Enter on it still hands the player the list. The player skips the file
	// and says why.
	ui.code(KeyCode::Enter);
	assert_eq!(
		sent(),
		[Command::Load(vec![a.clone(), gone]), Command::Jump(1)]
	);
	// Its path is absolute and `mix` isn't locked, so it still goes into
	// another list.
	ui.key('a');
	ui.code(KeyCode::Enter);
	let dead = format!("{}\n", music.join("gone.mp3").display());
	assert_eq!(file("far").as_deref(), Some(&*dead));
	assert_eq!(ui.rows()[1..5], mix);

	// `stuck` is locked. A remove, a reorder, and an add each write nothing,
	// and the alert gives the reason.
	ui.code(KeyCode::Esc);
	ui.key('j');
	ui.code(KeyCode::Enter);
	let tracks = ["‹ stuck  Esc", "", "┃ a.mp3", "┃ nowhere.mp3"].map(row);
	assert_eq!(ui.rows()[1..5], tracks);
	let refused = |ui: &mut Ui| {
		let alert = &ui.rows()[7];
		assert!(
			alert.contains("locked, a relative entry names no file: stuck"),
			"{alert}"
		);
		assert_eq!(file("stuck").as_deref(), Some(&*stuck));
		ui.wait(3000);
		assert_eq!(ui.rows()[7], row(""));
	};
	ui.key('d');
	refused(&mut ui);
	ui.press(KeyCode::Char('J'), KeyModifiers::SHIFT);
	refused(&mut ui);
	assert_eq!(ui.rows()[1..5], tracks);
	ui.key('a');
	ui.key('j');
	ui.key('j');
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));
	assert_eq!(ui.rows()[5], row("┃ ▶ stuck · 2"));
	ui.code(KeyCode::Enter);
	refused(&mut ui);
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));

	// That track has a file, so it still goes from `stuck` into another list.
	let mix = file("mix").unwrap() + &format!("{}\n", a.display());
	ui.key('k');
	ui.code(KeyCode::Enter);
	assert_eq!(file("mix").as_deref(), Some(&*mix));
	assert_eq!(ui.rows()[1..5], tracks);
	// The track with no file goes nowhere while `stuck` is locked, because the
	// other list would take a path that names nothing. A list that exists and
	// a new one both refuse it with the reason `stuck` gives, and nothing is
	// written.
	ui.key('j');
	ui.key('a');
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));
	ui.code(KeyCode::Enter);
	refused(&mut ui);
	ui.key('n');
	ui.key('z');
	ui.code(KeyCode::Enter);
	refused(&mut ui);
	assert_eq!(["far", "mix", "z"].map(file), [Some(dead), Some(mix), None]);
	ui.code(KeyCode::Esc);
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));

	// A rename rewrites no entry, so it still lands.
	ui.code(KeyCode::Esc);
	ui.code(KeyCode::Esc);
	ui.key('r');
	ui.key('x');
	ui.code(KeyCode::Enter);
	assert_eq!((file("stuck"), file("stuckx")), (None, Some(stuck)));
	assert_eq!(ui.rows()[6], row("┃ ▶ stuckx · 2"));
}

#[test]
fn browser_refresh() {
	let (music, lists) = folders(
		"browser_refresh",
		&[("mix", &["a.mp3", "gone.mp3", "a.mp3"]), ("to", &[])],
	);
	let [a, gone, far] = ["a.mp3", "gone.mp3", "far.mp3"].map(|name| music.join(name));
	fs::write(&a, "").unwrap();
	let line = |path: &Path| format!("{}\n", path.display());
	let path = |name: &str| lists.join(format!("{name}.m3u8"));
	let file = |name: &str| fs::read_to_string(path(name)).ok();
	// `bad` isn't UTF-8, so it can't be read. `stuck` holds a relative entry
	// that names no file, so it is locked, and the entry keeps its path beside
	// the playlist.
	fs::write(path("bad"), [0xff]).unwrap();
	fs::write(path("stuck"), line(&a) + "far.mp3\n").unwrap();
	let dead = lists.join("far.mp3");
	let colors = Colors {
		list_muted: Color::Yellow,
		list_missing: Color::Red,
		..Colors::default()
	};
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			colors,
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: Some(music.clone()),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	// The test holds the far end of the tag worker's channel, and reads the
	// paths `app` sent it. `heard` is the worker's answer for one file.
	let (worker, asked) = mpsc::channel();
	ui.app.tag(worker);
	let asked = || asked.try_iter().collect::<Vec<PathBuf>>();
	let heard = |ui: &mut Ui, path: &Path, missing| {
		let track = Track {
			path: path.into(),
			title: path.file_name().unwrap().to_string_lossy().into(),
			missing,
			..Track::default()
		};
		ui.app.update(Event::Tags(track), ui.now);
		ui.draw();
	};
	let row = |text: &str| format!("│{text:59}│");
	assert_eq!(
		ui.rows()[1..8],
		[
			"playlists · 5",
			"",
			"┃ ▶ library · 1",
			"┃ ▶ bad",
			"┃ ▶ mix · 3",
			"┃ ▶ stuck · 2",
			"┃ ▶ to · 0",
		]
		.map(row)
	);

	// Enter on a playlist that failed to read tries the read again. While it
	// still fails, the alert gives the reason the file has now, and no page
	// opens. Here the file went away, so the reason is a new one.
	fs::remove_file(path("bad")).unwrap();
	ui.key('j');
	ui.code(KeyCode::Enter);
	assert!(ui.rows()[7].contains(r#"no playlist named "bad""#));
	assert_eq!(ui.rows()[1], row("playlists · 5"));
	assert!(asked().is_empty());
	// Once the file reads, Enter opens the list, and the worker gets its row.
	fs::write(path("bad"), line(&a)).unwrap();
	ui.wait(3000);
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[1..4], ["‹ bad  Esc", "", "┃ a.mp3"].map(row));
	assert_eq!(asked(), [&*a]);
	// A list that read at the start and can't be read on an open gets the
	// same. Its row loses its count, because the shared data took the reason.
	fs::remove_file(path("to")).unwrap();
	ui.code(KeyCode::Esc);
	ui.key('G');
	ui.code(KeyCode::Enter);
	assert!(ui.rows()[7].contains(r#"no playlist named "to""#));
	assert_eq!(ui.rows()[1], row("playlists · 5"));
	ui.wait(3000);
	assert_eq!(ui.rows()[4], row("┃ ▶ bad · 1"));
	assert_eq!(ui.rows()[7], row("┃ ▶ to"));
	fs::write(path("to"), "").unwrap();
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[1..4], ["‹ to  Esc", "", "(empty)"].map(row));

	// `stuck` is the third playlist. Its relative entry names no file, so the
	// row holds the path beside the playlist. The worker gets both rows, and
	// it got nothing from the open that failed or from the empty list.
	let stuck = |ui: &Ui| ui.app.shared.playlists[2].tracks.clone();
	ui.code(KeyCode::Esc);
	ui.key('k');
	ui.code(KeyCode::Enter);
	let tracks = ["‹ stuck  Esc", "", "┃ a.mp3", "┃ far.mp3"].map(row);
	assert_eq!(ui.rows()[1..5], tracks);
	assert_eq!(stuck(&ui), Ok(vec![a.clone(), dead.clone()]));
	assert_eq!(asked(), [a.clone(), dead.clone()]);
	// Once the worker says the dead row's file is missing, the row is grey.
	// `a` on a grey row of a locked list is refused at the key, with the
	// reason `model` gives at the pick. No pick page opens, and no playlist
	// file changes.
	heard(&mut ui, &dead, true);
	ui.key('j');
	assert_eq!(ui.fg(3, 4), Color::Red);
	let before = ["bad", "mix", "stuck", "to"].map(file);
	ui.key('a');
	assert!(ui.rows()[7].contains("locked, a relative entry names no file: stuck"));
	assert_eq!(ui.rows()[1..5], tracks);
	assert_eq!(["bad", "mix", "stuck", "to"].map(file), before);
	ui.wait(3000);

	// The file turns up under the library folder behind vibez. Opening the
	// list again reads its file again, so the row holds the path under the
	// library folder, the copy's lock lifts with it, and that is the path the
	// worker gets.
	fs::write(&far, "").unwrap();
	ui.code(KeyCode::Esc);
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[1..5], tracks);
	assert_eq!(stuck(&ui), Ok(vec![a.clone(), far.clone()]));
	assert!(!ui.app.shared.playlists[2].locked);
	assert_eq!(asked(), [a.clone(), far.clone()]);
	// The row goes into another list under that path, which names a file.
	ui.key('j');
	ui.key('a');
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));
	ui.key('G');
	ui.code(KeyCode::Enter);
	assert_eq!(file("to"), Some(line(&far)));
	// The first move of the row lands, and so does the first remove. Neither
	// is refused as a change made outside vibez.
	ui.press(KeyCode::Char('K'), KeyModifiers::SHIFT);
	assert_eq!(file("stuck"), Some(line(&far) + &line(&a)));
	assert_eq!(ui.rows()[7], row(""));
	ui.key('d');
	assert_eq!(file("stuck"), Some(line(&a)));
	assert_eq!(ui.rows()[7], row(""));

	// An open has the worker read every row again, whatever the cache holds.
	// It gets each path once, in the list's order. `mix` holds `a` twice, and
	// the cache holds both of its paths. The changes above sent paths of
	// their own, and those are dropped first.
	ui.code(KeyCode::Esc);
	ui.key('k');
	heard(&mut ui, &a, false);
	heard(&mut ui, &gone, true);
	drop(asked());
	ui.code(KeyCode::Enter);
	assert_eq!(
		ui.rows()[1..6],
		["‹ mix  Esc", "", "┃ a.mp3", "┃ gone.mp3", "┃ a.mp3"].map(row)
	);
	assert_eq!(asked(), [a.clone(), gone.clone()]);
	// `gone` is an absolute entry with no file, so its row is grey. Its file
	// turns up, and the next open asks the worker again. The row heals when
	// the answer arrives.
	assert_eq!(ui.fg(3, 4), Color::Red);
	fs::write(&gone, "").unwrap();
	ui.code(KeyCode::Esc);
	ui.code(KeyCode::Enter);
	assert_eq!(asked(), [a.clone(), gone.clone()]);
	assert_eq!(ui.fg(3, 4), Color::Red);
	heard(&mut ui, &gone, false);
	assert_eq!(ui.fg(3, 4), Color::Yellow);
	// The library has no file to read, so opening it sends nothing.
	ui.code(KeyCode::Esc);
	ui.key('g');
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[1], row("‹ library  Esc"));
	assert!(asked().is_empty());

	// Two panes show `mix`, and the left one's cursor is on the last of its
	// three rows. The file gets shorter behind vibez. An open in the right
	// pane settles the left one too, so its cursor moves to the last row the
	// list has now.
	ui.code(KeyCode::Esc);
	ui.key('j');
	ui.key('j');
	ui.code(KeyCode::Enter);
	ui.key('G');
	ui.leader('v');
	fs::write(path("mix"), line(&a) + &line(&gone)).unwrap();
	ui.key('j');
	ui.key('j');
	ui.code(KeyCode::Enter);
	let pair = |text: &str| format!("│{text:29}│{text:29}│");
	assert_eq!(
		ui.rows()[1..6],
		["‹ mix  Esc", "", "┃ a.mp3", "┃ gone.mp3", ""].map(pair)
	);
	assert_eq!((ui.fg(1, 3), ui.fg(1, 4)), (Color::DarkGray, Color::Cyan));
	assert_eq!((ui.fg(31, 3), ui.fg(31, 4)), (Color::Cyan, Color::DarkGray));
}

#[test]
fn pick_lost_source() {
	let (music, lists) = folders("pick_lost_source", &[("to", &[])]);
	fs::write(music.join("a.mp3"), "").unwrap();
	let line = |path: &Path| format!("{}\n", path.display());
	let path = |name: &str| lists.join(format!("{name}.m3u8"));
	let file = |name: &str| fs::read_to_string(path(name)).ok();
	// The one entry of `stuck` is relative and names no file, so the list is
	// locked, and the entry keeps its path beside the playlist.
	fs::write(path("stuck"), "far.mp3\n").unwrap();
	let (dead, far) = (lists.join("far.mp3"), music.join("far.mp3"));
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: Some(music.clone()),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	let row = |text: &str| format!("│{text:59}│");
	let stuck = |ui: &Ui| ui.app.shared.playlists[0].tracks.clone();

	// The worker hasn't answered for the dead row, so the row isn't grey, and
	// `a` on it opens the pick page. The page keeps the path the row held.
	ui.key('j');
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[1..4], ["‹ stuck  Esc", "", "┃ far.mp3"].map(row));
	assert_eq!(stuck(&ui), Ok(vec![dead]));
	ui.key('a');
	assert_eq!(
		ui.rows()[1..5],
		["‹ add to  Esc", "", "┃ ▶ stuck · 1", "┃ ▶ to · 0"].map(row)
	);

	// The file turns up under the library folder behind vibez. `stuck` now
	// reads with the entry at that path, and its lock is gone, so the path
	// the pick page kept is one `stuck` no longer holds. It still names no
	// file. A list that exists refuses it, nothing is written, and the stale
	// pick page closes. `refused_add_heals` has the refusal of a new list.
	fs::write(&far, "").unwrap();
	let refused = |ui: &mut Ui| {
		let alert = &ui.rows()[7];
		assert!(
			alert.contains("no longer holds this track: stuck"),
			"{alert}"
		);
		assert_eq!(["to", "z"].map(file), [Some(String::new()), None]);
		ui.wait(3000);
		assert_eq!(ui.rows()[7], row(""));
	};
	ui.key('j');
	ui.code(KeyCode::Enter);
	refused(&mut ui);
	assert_eq!(ui.rows()[1], row("‹ stuck  Esc"));

	// The refusal read `stuck` again, so the row holds the path under the
	// library folder. That one goes into the other list at the next `a` and
	// pick.
	assert_eq!(stuck(&ui), Ok(vec![far.clone()]));
	ui.key('a');
	ui.key('j');
	ui.code(KeyCode::Enter);
	assert_eq!(file("to"), Some(line(&far)));
	assert_eq!(ui.rows()[1..4], ["‹ stuck  Esc", "", "┃ far.mp3"].map(row));
}

/// The alert's text on a frame nine rows high, without the box around it.
fn alerted(ui: &Ui) -> String {
	let row = &ui.rows()[7];
	let mut parts = row.rsplit('│');
	parts.nth(1).unwrap_or_default().trim().to_string()
}

#[test]
fn pick_failed_list() {
	let (music, lists) = folders("pick_failed_list", &[("src", &["a.mp3"])]);
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| music.join(name));
	let line = |path: &Path| format!("{}\n", path.display());
	// `bad` isn't UTF-8, so its read fails at the start.
	let file = lists.join("bad.m3u8");
	fs::write(&file, [0xff]).unwrap();
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: None,
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	let row = |text: &str| format!("│{text:59}│");
	let bad = |ui: &Ui| ui.app.shared.playlists[0].tracks.clone();
	let stored = bad(&ui).unwrap_err();
	ui.key('j');
	ui.code(KeyCode::Enter);
	ui.key('a');
	assert_eq!(
		ui.rows()[1..5],
		["‹ add to  Esc", "", "┃ ▶ bad", "┃ ▶ src · 1"].map(row)
	);

	// A pick of the failed list asks for the add, and the add reads the file.
	// The file went away behind vibez, so the alert gives that reason and
	// not the one the first read left. The pick page stays up.
	fs::remove_file(&file).unwrap();
	ui.code(KeyCode::Enter);
	assert_eq!(alerted(&ui), r#"no playlist named "bad""#);
	assert_ne!(alerted(&ui), stored);
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));
	ui.wait(3000);

	// The file is back and reads. The next pick puts the track behind the
	// one the file holds, the pick page closes, and the row has the list.
	fs::write(&file, line(&b)).unwrap();
	ui.code(KeyCode::Enter);
	assert_eq!(fs::read_to_string(&file).unwrap(), line(&b) + &line(&a));
	assert_eq!(alerted(&ui), "");
	assert_eq!(ui.rows()[1], row("‹ src  Esc"));
	assert_eq!(bad(&ui), Ok(vec![b, a]));
	ui.code(KeyCode::Esc);
	assert_eq!(
		ui.rows()[1..5],
		["playlists · 2", "", "┃ ▶ bad · 2", "┃ ▶ src · 1"].map(row)
	);
}

#[test]
fn playlist_reason_first() {
	let (music, lists) = folders("playlist_reason_first", &[]);
	let a = music.join("a.mp3");
	fs::write(&a, "").unwrap();
	// `mix` isn't UTF-8, so it can't be read. `stuck` holds a relative entry
	// that names no file, so it is locked.
	fs::create_dir_all(&lists).unwrap();
	fs::write(lists.join("mix.m3u8"), [0xff]).unwrap();
	fs::write(
		lists.join("stuck.m3u8"),
		format!("{}\nfar.mp3\n", a.display()),
	)
	.unwrap();
	let (mut ui, _) = browsing(
		81,
		9,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: Some(music),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);

	// Enter on the list that can't be read. The alert gives the read's reason
	// and then the playlist's name, and no part of the path to its file.
	ui.key('j');
	ui.code(KeyCode::Enter);
	let alert = alerted(&ui);
	let reason = alert.strip_suffix(": mix");
	assert!(reason.is_some_and(|r| !r.is_empty()), "{alert}");
	let folder = lists.display().to_string();
	assert!(
		!alert.contains(&folder) && !alert.contains("m3u8"),
		"{alert}"
	);
	ui.wait(3000);
	assert_eq!(alerted(&ui), "");

	// A remove from the locked list is refused, with the reason and then the
	// playlist's name.
	let locked = format!("{}: stuck", vibez::model::playlist::LOCKED);
	ui.key('j');
	ui.code(KeyCode::Enter);
	ui.key('d');
	assert_eq!(alerted(&ui), locked);
	ui.wait(3000);

	// The worker says the second row's file is missing, so the row is grey,
	// and `a` on it is refused at the key with the same text.
	let track = Track {
		path: lists.join("far.mp3"),
		title: "far.mp3".into(),
		missing: true,
		..Track::default()
	};
	ui.app.update(Event::Tags(track), ui.now);
	ui.key('j');
	ui.key('a');
	assert_eq!(alerted(&ui), locked);
}

#[test]
fn gone_reason_first() {
	let (music, lists) = folders("gone_reason_first", &[("to", &[])]);
	// The one entry of `stuck` is relative and names no file, so the entry
	// keeps its path beside the playlist.
	fs::write(lists.join("stuck.m3u8"), "far.mp3\n").unwrap();
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: Some(music.clone()),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);

	// The pick page keeps the path the row held. The file then turns up under
	// the library folder, so `stuck` reads with the entry at that path, and
	// the kept path is one it no longer holds. The alert gives that reason and
	// then the playlist's name.
	ui.key('j');
	ui.code(KeyCode::Enter);
	ui.key('a');
	fs::write(music.join("far.mp3"), "").unwrap();
	ui.key('j');
	ui.code(KeyCode::Enter);
	assert_eq!(alerted(&ui), "no longer holds this track: stuck");
	assert_eq!(
		fs::read_to_string(lists.join("to.m3u8")).unwrap(),
		String::new()
	);
}

#[test]
fn refused_add_heals() {
	let (music, lists) = folders("refused_add_heals", &[("to", &[])]);
	let line = |path: &Path| format!("{}\n", path.display());
	let path = |name: &str| lists.join(format!("{name}.m3u8"));
	let file = |name: &str| fs::read_to_string(path(name)).ok();
	// The one entry of `stuck` is relative and names no file, so the entry
	// keeps its path beside the playlist.
	fs::write(path("stuck"), "far.mp3\n").unwrap();
	let (beside, far) = (lists.join("far.mp3"), music.join("far.mp3"));
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: Some(music.clone()),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	// The test holds the far end of the tag worker's channel.
	let (worker, asked) = mpsc::channel();
	ui.app.tag(worker);
	let asked = || asked.try_iter().collect::<Vec<PathBuf>>();
	let row = |text: &str| format!("│{text:59}│");
	let stuck = |ui: &Ui| ui.app.shared.playlists[0].tracks.clone();
	let page = |ui: &Ui| ui.rows()[1..4].to_vec();
	let tracks = ["‹ stuck  Esc", "", "┃ far.mp3"].map(row);
	let refused = |ui: &mut Ui| {
		assert_eq!(alerted(ui), "no longer holds this track: stuck");
		ui.wait(3000);
		assert_eq!(ui.rows()[7], row(""));
	};

	// The pick page keeps the path the row held. The file then turns up under
	// the library folder, so `stuck` reads with the entry at that path, and
	// the kept path is one it no longer holds.
	ui.key('j');
	ui.code(KeyCode::Enter);
	ui.key('a');
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));
	assert_eq!(stuck(&ui), Ok(vec![beside.clone()]));
	fs::write(&far, "").unwrap();
	drop(asked());

	// A new list typed on the pick page is refused, and nothing is written,
	// so no file `z` is made. The refusal reads `stuck` again, so its row
	// holds the path under the library folder, and the worker gets that
	// path. The stale pick page closes, and the typed name goes with it.
	ui.key('n');
	ui.key('z');
	ui.code(KeyCode::Enter);
	assert_eq!(["to", "z"].map(file), [Some(String::new()), None]);
	assert_eq!(page(&ui), tracks);
	assert_eq!(stuck(&ui), Ok(vec![far.clone()]));
	assert_eq!(asked(), vec![far.clone()]);
	refused(&mut ui);
	// The next `a` and pick put the row's new path into the other list.
	ui.key('a');
	assert_eq!(ui.rows()[1], row("‹ add to  Esc"));
	ui.key('j');
	ui.code(KeyCode::Enter);
	assert_eq!(file("to"), Some(line(&far)));
	assert_eq!(page(&ui), tracks);

	// The file moves beside the playlist while the pick page is open again,
	// so the path the page kept is once more one `stuck` no longer holds. A
	// pick of a list that exists is refused the same way.
	ui.key('a');
	fs::remove_file(&far).unwrap();
	fs::write(&beside, "").unwrap();
	ui.key('j');
	ui.code(KeyCode::Enter);
	assert_eq!(["to", "z"].map(file), [Some(line(&far)), None]);
	assert_eq!(page(&ui), tracks);
	assert_eq!(stuck(&ui), Ok(vec![beside.clone()]));
	refused(&mut ui);
	// The next `a` and a new list take the row's new path.
	ui.key('a');
	ui.key('n');
	ui.key('z');
	ui.code(KeyCode::Enter);
	assert_eq!(file("z"), Some(line(&beside)));
	assert_eq!(page(&ui), tracks);
}

#[test]
fn refused_add_panes() {
	let (music, lists) = folders("refused_add_panes", &[("to", &[])]);
	let line = |path: &Path| format!("{}\n", path.display());
	let path = |name: &str| lists.join(format!("{name}.m3u8"));
	let file = |name: &str| fs::read_to_string(path(name)).ok();
	// `near` has its file under the library folder. `far` names no file, so
	// it keeps its path beside the playlist.
	fs::write(path("stuck"), "near.mp3\nfar.mp3\n").unwrap();
	let [near, far] = ["near.mp3", "far.mp3"].map(|name| music.join(name));
	let beside = lists.join("far.mp3");
	fs::write(&near, "").unwrap();
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: Some(music.clone()),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	// The four rows under the top border, in the left pane and the right.
	let panes = |ui: &Ui| {
		let rows = ui.rows();
		let pane = |n: usize| {
			let cut = |row: &String| row.split('│').nth(n).unwrap().trim_end().to_string();
			rows[1..5].iter().map(cut).collect::<Vec<_>>()
		};
		[pane(1), pane(2)]
	};
	let focus = |ui: &mut Ui, to: char| {
		ui.leader('f');
		ui.key(to);
		ui.code(KeyCode::Esc);
	};
	let refused = |ui: &mut Ui| {
		assert_eq!(alerted(ui), "no longer holds this track: stuck");
		ui.wait(3000);
		assert_eq!(alerted(ui), "");
	};
	let tracks = ["‹ stuck  Esc", "", "┃ near.mp3", "┃ far.mp3"].map(String::from);

	// The left pane types a name on the pick page for `near`, a path `stuck`
	// holds. The right pane opens the pick page for `far`, whose file then
	// turns up under the library folder, so its pick is refused.
	ui.key('j');
	ui.code(KeyCode::Enter);
	ui.key('a');
	ui.key('n');
	ui.key('q');
	ui.leader('v');
	ui.key('j');
	ui.code(KeyCode::Enter);
	ui.key('j');
	ui.key('a');
	fs::write(&far, "").unwrap();
	ui.key('j');
	ui.code(KeyCode::Enter);
	// The right pane's pick page closes. The left pane's page kept a path
	// `stuck` still holds, so it stays, and so does the name typed on it.
	let picking = ["name: q▏", "", "┃ ▶ stuck · 2", "┃ ▶ to · 0"].map(String::from);
	assert_eq!(panes(&ui), [picking.to_vec(), tracks.to_vec()]);
	refused(&mut ui);
	focus(&mut ui, 'h');
	ui.code(KeyCode::Enter);
	assert_eq!(file("q"), Some(line(&near)));
	assert_eq!(panes(&ui), [tracks.to_vec(), tracks.to_vec()]);

	// Both panes open the pick page for `far`, and the file moves beside the
	// playlist, so the path both pages kept is one `stuck` no longer holds.
	// The right pane's pick is refused, and both pick pages close.
	ui.key('j');
	ui.key('a');
	focus(&mut ui, 'l');
	ui.key('a');
	fs::remove_file(&far).unwrap();
	fs::write(&beside, "").unwrap();
	ui.key('k');
	ui.code(KeyCode::Enter);
	assert_eq!(file("to"), Some(String::new()));
	assert_eq!(panes(&ui), [tracks.to_vec(), tracks.to_vec()]);
	refused(&mut ui);
	// The left pane's cursor is still on `far`, so its next `a` and pick put
	// the row's new path into the other list, with no second refusal.
	focus(&mut ui, 'h');
	ui.key('a');
	ui.key('k');
	ui.code(KeyCode::Enter);
	assert_eq!(alerted(&ui), "");
	assert_eq!(file("to"), Some(line(&beside)));
	assert_eq!(panes(&ui), [tracks.to_vec(), tracks.to_vec()]);
}

#[test]
fn refused_name() {
	let (music, lists) = folders("refused_name", &[]);
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: Some(music),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	// `n`, the name, and Enter, and then Esc and the alert's time, so the
	// next name starts clean.
	let named = |ui: &mut Ui, name: &str| {
		ui.code(KeyCode::Esc);
		ui.wait(3000);
		ui.key('n');
		name.chars().for_each(|c| ui.key(c));
		ui.code(KeyCode::Enter);
		alerted(ui)
	};

	// A name can't end in a period. The alert gives the reason and then the
	// name in quotes.
	let why = "can't be a playlist's name";
	assert_eq!(
		named(&mut ui, "late night."),
		format!("{why}: \"late night.\"")
	);
	// The quotes show an empty name.
	assert_eq!(named(&mut ui, ""), format!("{why}: \"\""));

	// The alert holds 58 cells of this frame, and a long name leaves it wider
	// than that. It is cut at the right, so the reason stays whole and the
	// name loses its end.
	let long = format!("{}.", "a".repeat(48));
	assert_eq!(named(&mut ui, &long), format!("{why}: {long:?}")[..58]);

	// No name made a playlist.
	assert!(!lists.exists());
}

#[test]
fn no_duplicate_row() {
	let (_, lists) = folders(
		"no_duplicate_row",
		&[("loud", &["a.mp3", "b.mp3"]), ("soft", &["a.mp3"])],
	);
	let path = |name: &str| lists.join(format!("{name}.m3u8"));
	let file = |name: &str| fs::read_to_string(path(name)).ok();
	let (mut ui, _) = browsing(
		31,
		9,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	let row = |text: &str| format!("│{text:29}│");
	assert_eq!(
		ui.rows()[1..5],
		["playlists · 2", "", "┃ ▶ loud · 2", "┃ ▶ soft · 1"].map(row)
	);

	// A playlist whose file goes away behind vibez keeps its row. A new list
	// of that name takes the row's place, so the name has one row, and the
	// row holds what the new file does.
	fs::remove_file(path("soft")).unwrap();
	ui.key('n');
	"soft".chars().for_each(|c| ui.key(c));
	ui.code(KeyCode::Enter);
	assert_eq!(file("soft").as_deref(), Some(""));
	assert_eq!(
		ui.rows()[1..6],
		["playlists · 2", "", "┃ ▶ loud · 2", "┃ ▶ soft · 0", ""].map(row)
	);

	// A rename onto the name of such a row takes the row's place too. The
	// cursor is on `soft`, the list just made.
	fs::remove_file(path("loud")).unwrap();
	ui.key('r');
	assert_eq!(ui.rows()[1], row("name: soft▏"));
	for _ in 0..4 {
		ui.code(KeyCode::Backspace);
	}
	"loud".chars().for_each(|c| ui.key(c));
	ui.code(KeyCode::Enter);
	assert_eq!((file("soft"), file("loud").as_deref()), (None, Some("")));
	assert_eq!(
		ui.rows()[1..5],
		["playlists · 1", "", "┃ ▶ loud · 0", ""].map(row)
	);
}

#[test]
fn stale_row_case() {
	let (_, lists) = folders("stale_row_case", &[("Soft", &["a.mp3"]), ("loud", &[])]);
	let path = |name: &str| lists.join(format!("{name}.m3u8"));
	// The folder itself says whether it ignores letter case. Where it does,
	// `soft` names the file that `Soft` names.
	let folds = path("SOFT").exists();
	let (mut ui, _) = browsing(
		31,
		9,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	let row = |text: &str| format!("│{text:29}│");
	let shows = |ui: &Ui, folded: [&str; 5], apart: [&str; 5]| {
		let rows = if folds { folded } else { apart };
		assert_eq!(ui.rows()[1..6], rows.map(row));
	};
	let name = |ui: &mut Ui, name: &str| {
		name.chars().for_each(|c| ui.key(c));
		ui.code(KeyCode::Enter);
	};

	// The file of `Soft` goes away behind vibez, and its row stays. A new
	// list named `soft` is that row's file where the folder ignores letter
	// case, so the row goes and the file has one row. Where the folder tells
	// the two apart, `Soft` still names no file, and its row stays.
	fs::remove_file(path("Soft")).unwrap();
	ui.key('n');
	name(&mut ui, "soft");
	assert_eq!(fs::read_to_string(path("soft")).unwrap(), "");
	shows(
		&ui,
		["playlists · 2", "", "┃ ▶ loud · 0", "┃ ▶ soft · 0", ""],
		[
			"playlists · 3",
			"",
			"┃ ▶ Soft · 1",
			"┃ ▶ loud · 0",
			"┃ ▶ soft · 0",
		],
	);

	// A rename onto another letter case of such a row's name goes the same
	// way. The cursor is on `soft`, the list just made.
	fs::remove_file(path("loud")).unwrap();
	ui.key('r');
	assert_eq!(ui.rows()[1], row("name: soft▏"));
	for _ in 0..4 {
		ui.code(KeyCode::Backspace);
	}
	name(&mut ui, "LOUD");
	assert_eq!(fs::read_to_string(path("LOUD")).unwrap(), "");
	shows(
		&ui,
		["playlists · 1", "", "┃ ▶ LOUD · 0", "", ""],
		[
			"playlists · 3",
			"",
			"┃ ▶ LOUD · 0",
			"┃ ▶ Soft · 1",
			"┃ ▶ loud · 0",
		],
	);

	// A rename to another letter case of a list's own name keeps that list's
	// row, on every file system.
	ui.key('r');
	for _ in 0..4 {
		ui.code(KeyCode::Backspace);
	}
	name(&mut ui, "Loud");
	shows(
		&ui,
		["playlists · 1", "", "┃ ▶ Loud · 0", "", ""],
		[
			"playlists · 3",
			"",
			"┃ ▶ Loud · 0",
			"┃ ▶ Soft · 1",
			"┃ ▶ loud · 0",
		],
	);
}

#[test]
fn bad_paths_shell() {
	let (music, lists) = folders("bad_paths_shell", &[]);
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| music.join(name));
	fs::write(&a, "").unwrap();
	fs::write(&b, "").unwrap();
	let line = |path: &Path| format!("{}\n", path.display());
	let file = |name: &str| fs::read_to_string(lists.join(format!("{name}.m3u8"))).ok();
	let (mut ui, _) = browsing(
		31,
		9,
		Settings {
			library: config::Library {
				path: Some(music.clone()),
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	// The test holds the far end of the tag worker's channel, and reads the
	// paths `app` sent it. The cache holds the tags of `a` and none for `b`.
	let (worker, asked) = mpsc::channel();
	ui.app.tag(worker);
	let asked = || asked.try_iter().collect::<Vec<PathBuf>>();
	tags(&mut ui, &a, "jane doe", "converge");

	// A list named on the pick page starts with the track. The worker is
	// asked for a track of the new list that the cache lacks, and for none
	// that it holds.
	ui.code(KeyCode::Enter);
	ui.key('a');
	ui.key('n');
	ui.key('x');
	ui.code(KeyCode::Enter);
	assert_eq!(file("x"), Some(line(&a)));
	assert!(asked().is_empty());
	ui.key('j');
	ui.key('a');
	ui.key('n');
	ui.key('y');
	ui.code(KeyCode::Enter);
	assert_eq!(file("y"), Some(line(&b)));
	assert_eq!(asked(), [b]);
}

#[test]
fn tag_screen() {
	let (music, lists) = folders("tag_screen", &[("mix", &["a.mp3", "b.mp3"])]);
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| music.join(name));
	let mut ui = Ui::new(
		61,
		19,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: None,
				playlists: Some(lists),
				defaulted: false,
			},
			..quiet()
		},
	);
	ui.app.scan(None, None, ui.now);
	ui.leader('n');
	let row = |text: &str| format!("│{text:59}│");
	// With no track the pane holds the screen's name.
	assert_eq!(ui.rows()[1], row("track metadata"));

	// The test holds the far ends of the tag worker's two channels. No file
	// is read here, so the test sends what the worker would.
	let (worker, asked) = mpsc::channel();
	ui.app.tag(worker);
	let (worker, wanted) = mpsc::channel();
	ui.app.sheet(worker);
	let asked = || asked.try_iter().collect::<Vec<PathBuf>>();
	let wanted = || wanted.try_iter().collect::<Vec<PathBuf>>();
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone(), b.clone()]);
	let hear = |ui: &mut Ui, event| {
		ui.app.update(event, ui.now);
		ui.draw();
	};
	let read = |ui: &mut Ui, sheet: &Tags| hear(ui, Event::Sheet(Box::new(sheet.clone())));

	// When the player names a track, line 1 holds the file's name at once,
	// and the worker is asked for that track's full tags.
	hear(&mut ui, Event::Player(player::Event::Track(0)));
	assert_eq!(ui.rows()[1..3], ["a.mp3", ""].map(row));
	assert_eq!(wanted(), [&*a]);
	assert_eq!(asked(), [&*a]);

	// The worker's answer fills the rows: the ten fields, the other frames,
	// the format, and the length.
	let value = |text: &str| Value {
		text: text.into(),
		locked: None,
	};
	let other = |name: &str, text: &str| Row {
		name: name.into(),
		text: text.into(),
	};
	let mut sheet = Tags {
		path: a.clone(),
		fields: [
			"jane doe",
			"converge",
			"jane doe (album)",
			"converge (band)",
			"12/12",
			"1",
			"2001-09-04",
			"Metalcore / Hardcore",
			"",
			"loud",
		]
		.map(value),
		rows: vec![
			other("TXXX", "mood: loud"),
			other("APIC", "image/png, 7 bytes"),
		],
		format: "mp3, ID3v2.3".into(),
		length: Duration::from_secs(694),
		locked: None,
	};
	sheet.fields[Field::Genre as usize].locked = Some(SEVERAL);
	read(&mut ui, &sheet);
	let page = [
		"a.mp3",
		"┃ title         jane doe",
		"┃ artist        converge",
		"┃ album         jane doe (album)",
		"┃ album artist  converge (band)",
		"┃ track         12/12",
		"┃ disc          1",
		"┃ date          2001-09-04",
		"┃ genre         Metalcore / Hardcore",
		"┃ composer",
		"┃ comment       loud",
		"┃ TXXX          mood: loud",
		"┃ APIC          image/png, 7 bytes",
		"┃ format        mp3, ID3v2.3",
		"┃ length        11:34",
		"",
		"",
	]
	.map(row);
	assert_eq!(ui.rows()[1..18], page);

	// `j` and `k` move the cursor, and so do the arrows. It wraps at both
	// ends. The cursor's row has the selected bar.
	let cursor = |ui: &Ui| (2..16).position(|y| ui.fg(1, y) == Color::Cyan);
	assert_eq!(cursor(&ui), Some(0));
	ui.key('k');
	assert_eq!(cursor(&ui), Some(13));
	ui.key('j');
	assert_eq!(cursor(&ui), Some(0));
	ui.key('j');
	ui.code(KeyCode::Down);
	assert_eq!(cursor(&ui), Some(2));
	ui.code(KeyCode::Up);
	assert_eq!(cursor(&ui), Some(1));
	for _ in 0..12 {
		ui.key('j');
	}
	assert_eq!(cursor(&ui), Some(13));

	// Enter on a field with several values raises the alert with the field's
	// label and the reason, and no field opens: the frame is as it was once
	// the alert is gone, and `k` still moves the cursor.
	for _ in 0..6 {
		ui.key('k');
	}
	assert_eq!(cursor(&ui), Some(7));
	let before = ui.rows();
	ui.code(KeyCode::Enter);
	assert!(ui.rows()[17].contains(&format!("│ genre: {SEVERAL} │")));
	ui.wait(3000);
	assert_eq!(ui.rows(), before);
	ui.key('k');
	assert_eq!(cursor(&ui), Some(6));
	// Enter on a row that is no field does nothing. The rows are another
	// frame, the format, and the length.
	for at in [10, 12, 13] {
		while cursor(&ui) != Some(at) {
			ui.key('j');
		}
		let before = ui.rows();
		ui.code(KeyCode::Enter);
		assert_eq!(ui.rows(), before, "row {at}");
	}

	// A pane too short for the rows scrolls them under line 1. This one has
	// room for five, and the default `[list] scrolloff` of 3 is cut to 2
	// there, so the window moves when the cursor leaves its middle row.
	ui.resize(61, 8);
	for _ in 0..13 {
		ui.key('k');
	}
	let top = ["title", "artist", "album", "album artist", "track", "disc"];
	let shows = |ui: &Ui, first: usize| {
		let rows = ui.rows();
		assert_eq!(rows[1], row("a.mp3"));
		for (label, line) in top[first..first + 5].iter().zip(&rows[2..7]) {
			assert!(line.starts_with(&format!("│┃ {label:12}  ")), "{line}");
		}
	};
	shows(&ui, 0);
	ui.key('j');
	ui.key('j');
	shows(&ui, 0);
	ui.key('j');
	shows(&ui, 1);
	assert_eq!(ui.fg(1, 4), Color::Cyan);
	ui.key('k');
	shows(&ui, 0);
	ui.resize(61, 19);

	// A file that can't be edited has `read-only` on line 1. Enter and `w`
	// each raise the alert with the reason and then the file's name, and no
	// field opens.
	sheet.locked = Some(TWO_TAGS.into());
	read(&mut ui, &sheet);
	assert_eq!(ui.rows()[1], row("a.mp3  read-only"));
	let before = ui.rows();
	for key in [KeyCode::Enter, KeyCode::Char('w')] {
		ui.code(key);
		assert!(ui.rows()[17].contains(&format!("│ {TWO_TAGS}: a.mp3 │")));
		ui.wait(3000);
		assert_eq!(ui.rows(), before);
	}

	// An answer for a track that isn't current is dropped. When the player
	// moves on, the rows go with the old track, the worker is asked for the
	// new one, and its answer fills the rows again.
	sheet.path = b.clone();
	sheet.locked = None;
	read(&mut ui, &sheet);
	assert_eq!(ui.rows(), before);
	hear(&mut ui, Event::Player(player::Event::Track(1)));
	assert_eq!(ui.rows()[1..3], ["b.mp3", ""].map(row));
	assert_eq!(wanted(), [&*b]);
	read(&mut ui, &sheet);
	assert_eq!(
		ui.rows()[1..3],
		["b.mp3", "┃ title         jane doe"].map(row)
	);
	assert_eq!(asked(), [&*b]);
	// Opening a playlist sends the worker every row of it, and asks for the
	// full tags of none.
	ui.leader('n');
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[1], row("‹ mix  Esc"));
	assert_eq!(asked(), [a, b]);
	assert!(wanted().is_empty());

	// The alert is cut at the right, and the reason leads it. So at 80
	// columns a read-only file with a name of 78 characters still shows its
	// whole reason, and the name is what loses its end.
	let name = "03 - The Example Orchestra - A Long Movement Title (Live, Remastered 2011).mp3";
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![music.join(name)]);
	ui.leader('p');
	ui.resize(80, 19);
	hear(&mut ui, Event::Player(player::Event::Track(0)));
	sheet.path = music.join(name);
	sheet.locked = Some(TWO_TAGS.into());
	read(&mut ui, &sheet);
	assert!(ui.rows()[1].ends_with("…  read-only│"));
	ui.code(KeyCode::Enter);
	let alert = format!("│ {TWO_TAGS}: 03 - The Example Orchestra");
	assert!(ui.rows()[17].starts_with(&alert), "{}", ui.rows()[17]);
}

/// One text frame of an ID3v2.4 tag. ID3v2.4.0-structure §4, ID3v2 frame
/// overview: a frame is a four character ID, the size of its body as a
/// synchsafe integer, two flag bytes, and the body. ID3v2.4.0-frames §4.2,
/// Text information frames: the body is an encoding byte, $00 for
/// ISO-8859-1, and the text.
fn text_frame(id: &str, text: &str) -> Vec<u8> {
	// A size under 128 is its own synchsafe form.
	assert!(text.is_ascii() && text.len() < 127);
	let size = [0, 0, 0, text.len() as u8 + 1];
	[id.as_bytes(), &size, &[0, 0, 0], text.as_bytes()].concat()
}

/// The text of the first frame with this ID in the ID3v2.4 tag at the start
/// of `file`. It walks the file's bytes, so the tag reader that wrote the
/// file is not the one that reads it back. ID3v2.4.0-structure §3.1, ID3v2
/// header: the tag is "ID3", the version $04 00, a flags byte, and the size
/// of what follows as a synchsafe integer, seven bits to a byte. The frames
/// follow, and any padding after them is $00 bytes.
fn text_of(file: &Path, id: &str) -> Option<String> {
	let bytes = fs::read(file).unwrap();
	assert_eq!(bytes[..6], *b"ID3\x04\x00\x00");
	let synchsafe = |size: &[u8]| size.iter().fold(0, |n, byte| n << 7 | usize::from(*byte));
	let mut rest = &bytes[10..10 + synchsafe(&bytes[6..10])];
	while rest.first().is_some_and(|byte| *byte != 0) {
		let (body, next) = rest[10..].split_at(synchsafe(&rest[4..8]));
		if rest[..4] == *id.as_bytes() {
			// The encoding byte is $00 for ISO-8859-1 or $03 for UTF-8, and
			// ASCII text reads the same in both. A $00 may end the text.
			assert!(matches!(body[0], 0 | 3), "encoding {}", body[0]);
			let text = str::from_utf8(&body[1..]).unwrap();
			return Some(text.trim_end_matches('\0').into());
		}
		rest = next;
	}
	None
}

#[test]
fn tag_edit() {
	let (music, lists) = folders("tag_edit", &[("mix", &["a.mp3", "b.mp3"])]);
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| music.join(name));
	// `a` is a real mp3 with an ID3v2.4 tag built here byte by byte, and `b`
	// is the audio alone.
	let audio = fs::read(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/tests/fixtures/quiet.mp3"
	))
	.unwrap();
	let frames = [
		text_frame("TIT2", "jane doe"),
		text_frame("TPE1", "converge"),
		text_frame("TRCK", "12"),
	]
	.concat();
	assert!(frames.len() < 128);
	let header = [b"ID3\x04\x00\x00\x00\x00\x00", &[frames.len() as u8][..]].concat();
	fs::write(&a, [&header[..], &frames, &audio].concat()).unwrap();
	fs::write(&b, &audio).unwrap();
	assert_eq!(text_of(&a, "TIT2").as_deref(), Some("jane doe"));

	// The marker is not the default one.
	let mut ui = Ui::new(
		61,
		19,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: None,
				playlists: Some(lists),
				defaulted: false,
			},
			symbols: config::Symbols {
				unsaved: "+".into(),
				..config::Symbols::default()
			},
			..quiet()
		},
	);
	ui.app.scan(None, None, ui.now);
	ui.leader('n');
	let row = |text: &str| format!("│{text:59}│");
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone(), b.clone()]);
	// The test stands in for the tag worker. It reads a file's full tags
	// with the call the worker makes, on its own thread, and sends them.
	let current = |ui: &mut Ui, at: usize, path: &Path| {
		ui.app
			.update(Event::Player(player::Event::Track(at)), ui.now);
		ui.app
			.update(Event::Sheet(Box::new(Tags::read(path))), ui.now);
		ui.draw();
	};
	tags(&mut ui, &a, "jane doe", "converge");
	current(&mut ui, 0, &a);
	let page = |ui: &Ui| ui.rows()[1..7].to_vec();
	let plain = [
		"a.mp3",
		"┃ title         jane doe",
		"┃ artist        converge",
		"┃ album",
		"┃ album artist",
		"┃ track         12",
	]
	.map(row);
	assert_eq!(page(&ui), plain);

	// Enter opens the field under the cursor, with its value on its row and
	// the cursor after it. Every character typed goes into it, the tag
	// screen's own keys among them.
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], row("┃ title         jane doe▏"));
	for _ in 0..3 {
		ui.code(KeyCode::Backspace);
	}
	"wujk".chars().for_each(|c| ui.key(c));
	assert_eq!(ui.rows()[2], row("┃ title         jane wujk▏"));
	// Esc drops what was typed.
	ui.code(KeyCode::Esc);
	assert_eq!(page(&ui), plain);
	// Enter accepts it. The row then has the `[symbols] unsaved` marker, and
	// the file is as it was.
	let retitle = |ui: &mut Ui| {
		ui.code(KeyCode::Enter);
		for _ in 0..3 {
			ui.code(KeyCode::Backspace);
		}
		"wujk".chars().for_each(|c| ui.key(c));
		ui.code(KeyCode::Enter);
	};
	retitle(&mut ui);
	let edited = row("┃ title         jane wujk +");
	assert_eq!(ui.rows()[2], edited);
	assert_eq!(ui.fg(27, 2), Color::Cyan);
	assert_eq!(text_of(&a, "TIT2").as_deref(), Some("jane doe"));
	// A field opens again with its unsaved value, and a value typed back to
	// the file's own is no edit.
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], row("┃ title         jane wujk▏ +"));
	for _ in 0..4 {
		ui.code(KeyCode::Backspace);
	}
	"doe".chars().for_each(|c| ui.key(c));
	ui.code(KeyCode::Enter);
	assert_eq!(page(&ui), plain);

	// A track that is no number raises an alert with the field's label and
	// the reason, and the field stays open.
	retitle(&mut ui);
	for _ in 0..4 {
		ui.key('j');
	}
	ui.code(KeyCode::Enter);
	ui.key('x');
	ui.code(KeyCode::Enter);
	assert!(ui.rows()[17].contains(&format!("│ track: {NUMBER} │")));
	assert_eq!(ui.rows()[6], row("┃ track         12x▏"));
	ui.wait(3000);
	// With the `x` gone and a total typed, the value is accepted.
	ui.code(KeyCode::Backspace);
	"/13".chars().for_each(|c| ui.key(c));
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[6], row("┃ track         12/13 +"));

	// `u` drops every unsaved edit, and the markers with them.
	ui.key('u');
	for _ in 0..4 {
		ui.key('k');
	}
	assert_eq!(page(&ui), plain);

	// A pane with an unsaved edit stays on its track when the current track
	// changes. Once the edit is dropped it shows the current track.
	retitle(&mut ui);
	current(&mut ui, 1, &b);
	assert_eq!(ui.rows()[1..3], [row("a.mp3"), edited.clone()]);
	ui.key('u');
	assert_eq!(ui.rows()[1..3], ["b.mp3", "┃ title"].map(row));
	current(&mut ui, 0, &a);
	assert_eq!(page(&ui), plain);

	// A save that fails raises an alert that ends with the file's name, and
	// the edit stays unsaved. Here the file is away while `w` is pressed.
	retitle(&mut ui);
	let away = music.join("away.mp3");
	fs::rename(&a, &away).unwrap();
	ui.key('w');
	assert!(ui.rows()[17].contains(&format!("│ {NO_FILE}: a.mp3 │")));
	assert_eq!(ui.rows()[2], edited);
	fs::rename(&away, &a).unwrap();
	ui.wait(3000);

	// `w` writes the file, and the title read back from the file's bytes is
	// the typed one. The marker is gone, and no alert is up.
	ui.key('w');
	assert_eq!(text_of(&a, "TIT2").as_deref(), Some("jane wujk"));
	assert_eq!(text_of(&a, "TPE1").as_deref(), Some("converge"));
	assert_eq!(
		ui.rows()[1..3],
		["a.mp3", "┃ title         jane wujk"].map(row)
	);
	assert_eq!(ui.rows()[17], row(""));
	// Now playing shows the new title at once, and so does the file's row in
	// the browser.
	ui.leader('p');
	assert_eq!(ui.rows()[1], row("converge jane wujk"));
	ui.leader('n');
	ui.leader('n');
	ui.code(KeyCode::Enter);
	assert_eq!(
		ui.rows()[1..5],
		["‹ mix  Esc", "", "┃ ● jane wujk · converge", "┃ b.mp3"].map(row)
	);
}

#[test]
fn v1_only() {
	let (music, lists) = folders("v1_only", &[("mix", &["a.mp3", "b.mp3"])]);
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| music.join(name));
	let audio = fs::read(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/tests/fixtures/quiet.mp3"
	))
	.unwrap();
	// Each file is the audio and an ID3v1 tag, with no ID3v2 tag. ID3v2.2.0
	// §A.2, ID3v1 Implementation: the tag is the file's last 128 bytes,
	// "TAG", a title, an artist, and an album of 30 bytes each, a year of 4,
	// a comment of 30, and a genre byte. §A.4, Track addition - ID3v1.1: a
	// $00 in the comment's 29th byte makes its 30th the track. ID3v2.3
	// Appendix A, Genre List from ID3v1, has Metal as genre 9 and ends at
	// genre 125, so it gives 126 no name.
	let field = |text: &str, size: usize| [text.as_bytes(), &vec![0; size - text.len()]].concat();
	let old = |genre: u8| {
		let old = [
			b"TAG",
			&field("jane doe", 30)[..],
			&field("converge", 30),
			&field("you fail me", 30),
			b"2004",
			&field("", 28),
			&[0, 12, genre],
		]
		.concat();
		assert_eq!(old.len(), 128);
		old
	};
	fs::write(&a, [&audio[..], &old(9)].concat()).unwrap();
	fs::write(&b, [&audio[..], &old(126)].concat()).unwrap();

	let mut ui = Ui::new(
		61,
		19,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			library: config::Library {
				path: None,
				playlists: Some(lists),
				defaulted: false,
			},
			..quiet()
		},
	);
	ui.app.scan(None, None, ui.now);
	ui.leader('n');
	let row = |text: &str| format!("│{text:59}│");
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone(), b.clone()]);
	// The test stands in for the tag worker, as in `tag_edit`.
	let current = |ui: &mut Ui, at: usize, path: &Path| {
		ui.app
			.update(Event::Player(player::Event::Track(at)), ui.now);
		ui.app
			.update(Event::Sheet(Box::new(Tags::read(path))), ui.now);
		ui.draw();
	};

	// The tag screen shows the six values the ID3v1 tag holds, and a genre
	// byte the list doesn't name shows as no genre.
	let shown = |album: &str, genre: &str| {
		[
			"┃ title         jane doe".to_string(),
			"┃ artist        converge".to_string(),
			format!("┃ album         {album}"),
			"┃ album artist".to_string(),
			"┃ track         12".to_string(),
			"┃ disc".to_string(),
			"┃ date          2004".to_string(),
			format!("┃ genre         {genre}").trim_end().to_string(),
			"┃ composer".to_string(),
			"┃ comment".to_string(),
		]
		.map(|text| row(&text))
	};
	tags(&mut ui, &b, "jane doe", "converge");
	current(&mut ui, 1, &b);
	assert_eq!(ui.rows()[1], row("b.mp3"));
	assert_eq!(ui.rows()[2..12], shown("you fail me", ""));
	tags(&mut ui, &a, "jane doe", "converge");
	current(&mut ui, 0, &a);
	assert_eq!(ui.rows()[1], row("a.mp3"));
	assert_eq!(ui.rows()[2..12], shown("you fail me", "Metal"));

	// The file can be edited. A new album is typed and saved.
	ui.key('j');
	ui.key('j');
	ui.code(KeyCode::Enter);
	for _ in 0..2 {
		ui.code(KeyCode::Backspace);
	}
	"us".chars().for_each(|c| ui.key(c));
	ui.code(KeyCode::Enter);
	ui.key('w');
	assert_eq!(ui.rows()[17], row(""));
	assert_eq!(ui.rows()[2..12], shown("you fail us", "Metal"));
	// The file's first save gave it an ID3v2.4 tag, which holds the values
	// the screen showed and the edit. ID3v2.4.0-frames §4.2.1 to §4.2.5 name
	// the frames.
	for (id, text) in [
		("TIT2", "jane doe"),
		("TPE1", "converge"),
		("TALB", "you fail us"),
		("TRCK", "12"),
		("TDRC", "2004"),
		("TCON", "Metal"),
	] {
		assert_eq!(text_of(&a, id).as_deref(), Some(text), "{id}");
	}
	// The ID3v1 tag holds the new album, and no other byte of it differs.
	let saved = fs::read(&a).unwrap();
	let tail = &saved[saved.len() - 128..];
	let before = old(9);
	assert_eq!(tail[63..93], field("you fail us", 30));
	assert!(tail[..63] == before[..63] && tail[93..] == before[93..]);
}

#[test]
fn paste() {
	let (music, lists) = folders("paste", &[("mix", &["a.mp3"])]);
	let a = music.join("a.mp3");
	// A real mp3 with an ID3v2.4 tag built here byte by byte.
	let audio = fs::read(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/tests/fixtures/quiet.mp3"
	))
	.unwrap();
	let frames = [text_frame("TIT2", "one"), text_frame("TPE1", "artist")].concat();
	assert!(frames.len() < 128);
	let header = [b"ID3\x04\x00\x00\x00\x00\x00", &[frames.len() as u8][..]].concat();
	fs::write(&a, [&header[..], &frames, &audio].concat()).unwrap();
	let file = fs::read(&a).unwrap();

	let mut ui = Ui::new(
		61,
		19,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	ui.app.scan(None, None, ui.now);
	ui.leader('n');
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone()]);
	ui.app
		.update(Event::Player(player::Event::Track(0)), ui.now);
	ui.app
		.update(Event::Sheet(Box::new(Tags::read(&a))), ui.now);
	ui.draw();
	let row = |text: &str| format!("│{text:59}│");
	// With bracketed paste on, the terminal hands a paste over as one event.
	let paste = |ui: &mut Ui, text: &str| {
		ui.app.update(Event::Paste(text.into()), ui.now);
		ui.draw();
	};
	let plain = ui.rows();
	assert_eq!(plain[1..3], ["a.mp3", "┃ title         one"].map(row));

	// With no field open a paste goes nowhere. As keys, the first break of
	// this one opened the title, the second accepted it, and the `w` after
	// it saved the file. No field opens, and no edit is held, so `w` has
	// nothing to write.
	paste(&mut ui, "\rsome text\rwhatever follows\r");
	assert_eq!(ui.rows(), plain);
	ui.key('w');
	assert_eq!(ui.rows(), plain);
	assert_eq!(fs::read(&a).unwrap(), file);

	// With the title open, a paste goes in at the cursor as one line, after
	// what was typed. A break inside it is a space, and the field stays open.
	ui.code(KeyCode::Enter);
	ui.key('-');
	paste(&mut ui, "a\nb");
	assert_eq!(ui.rows()[2], row("┃ title         one-a b▏"));
	// A break at either end is dropped and a run of breaks is one space. A
	// tab is a space, and any other control character is dropped.
	ui.code(KeyCode::Left);
	paste(&mut ui, "\r\n\nc\r\n\r\nd\te\x1bf\n");
	assert_eq!(ui.rows()[2], row("┃ title         one-a c d ef▏b"));
	// As keys, this paste accepted its first line and saved it with the
	// first `w` of its second. As a paste it is text, and nothing is
	// accepted or written.
	paste(&mut ui, "My Title\rwww.example.com\r");
	let held = row("┃ title         one-a c d efMy Title www.example.com▏b");
	assert_eq!(ui.rows()[2], held);
	assert_eq!(fs::read(&a).unwrap(), file);
	// In another mode a paste goes nowhere, and the open field waits.
	ui.leader('f');
	paste(&mut ui, "lost");
	ui.code(KeyCode::Esc);
	assert_eq!(ui.rows()[2], held);
	ui.code(KeyCode::Esc);
	assert_eq!(ui.rows(), plain);
	assert_eq!(fs::read(&a).unwrap(), file);

	// The browser's name takes a paste by the same rule, and the paste
	// accepts nothing, so no list is made.
	ui.leader('n');
	let top = ui.rows();
	assert_eq!(top[1..4], ["playlists · 1", "", "┃ ▶ mix · 1"].map(row));
	ui.key('n');
	ui.key('m');
	paste(&mut ui, "\ni\tx\r\ny\x07z\n");
	assert_eq!(ui.rows()[1], row("name: mi x yz▏"));
	assert_eq!(fs::read_dir(&lists).unwrap().count(), 1);
	ui.code(KeyCode::Esc);
	// A find takes one too.
	ui.key('/');
	paste(&mut ui, "\nm\nx\n");
	assert_eq!(ui.rows()[1], row("find: m x  1 of 1"));
	ui.code(KeyCode::Esc);
	// The delete question takes keys, and a pasted `y` is no key.
	ui.key('d');
	paste(&mut ui, "y");
	assert_eq!(ui.rows()[1], row("delete mix? y/n"));
	ui.code(KeyCode::Esc);
	// With nothing open, a paste presses no browser key.
	paste(&mut ui, "d\ry");
	assert_eq!(ui.rows(), top);
	assert!(lists.join("mix.m3u8").exists());
}

#[test]
fn list_wrap() {
	let names: Vec<String> = (1..=12).map(|n| format!("{n:02}.mp3")).collect();
	let tracks: Vec<&str> = names.iter().map(String::as_str).collect();
	let (music, lists) = folders(
		"list_wrap",
		&[("long", &tracks), ("mid", &[]), ("zed", &[])],
	);
	let (mut ui, _) = browsing(
		20,
		9,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	// The row the cursor is on, and the first track a list shows.
	let cursor = |ui: &Ui| (3..8).find(|y| ui.fg(1, *y) == Color::Cyan);
	let first = |ui: &Ui| ui.rows()[3].chars().skip(3).take(2).collect::<String>();

	// The top page has three rows. Up on the first lands on the last, and
	// Down from there lands back on the first.
	ui.code(KeyCode::Up);
	let up = cursor(&ui);
	ui.code(KeyCode::Down);
	assert_eq!((up, cursor(&ui)), (Some(5), Some(3)));

	// Twelve tracks in five rows. A page down on the last row stays on it.
	ui.code(KeyCode::Enter);
	ui.key('G');
	ui.code(KeyCode::PageDown);
	assert_eq!((first(&ui), cursor(&ui)), ("08".into(), Some(7)));
	// `J` has no row to move the last track to, so the file is as it was.
	let file = lists.join("long.m3u8");
	let before = fs::read_to_string(&file).unwrap();
	ui.key('J');
	assert_eq!(fs::read_to_string(&file).unwrap(), before);
	// `j` lands on the first track, and the window is back at the top.
	ui.key('j');
	assert_eq!((first(&ui), cursor(&ui)), ("01".into(), Some(3)));

	// A find wraps inside the rows it shows, here `02.mp3` and `12.mp3`.
	ui.key('/');
	ui.key('2');
	ui.code(KeyCode::Enter);
	ui.key('G');
	ui.key('j');
	assert_eq!((first(&ui), cursor(&ui)), ("02".into(), Some(3)));

	// A find with no match leaves an empty page, and a step there moves
	// nothing.
	ui.key('/');
	ui.key('z');
	ui.code(KeyCode::Enter);
	let before = ui.buffer();
	for key in ['j', 'k'] {
		ui.key(key);
		assert_eq!(ui.buffer(), before, "{key}");
	}

	// The tag screen's twelve rows wrap the same way.
	let (player, _sent) = mpsc::channel();
	let path = music.join(&names[0]);
	ui.app.load(player, vec![path.clone()]);
	ui.app
		.update(Event::Player(player::Event::Track(0)), ui.now);
	let sheet = Tags {
		path,
		..Tags::default()
	};
	ui.app.update(Event::Sheet(Box::new(sheet)), ui.now);
	ui.leader('p');
	ui.resize(20, 16);
	let cursor = |ui: &Ui| (2..14).position(|y| ui.fg(1, y) == Color::Cyan);
	ui.code(KeyCode::Up);
	let up = cursor(&ui);
	ui.code(KeyCode::Down);
	assert_eq!((up, cursor(&ui)), (Some(11), Some(0)));
}

#[test]
fn narrow_tag_pane() {
	let (music, _) = folders("narrow_tag_pane", &[]);
	let a = music.join("a.mp3");
	// The smallest pane, 14 columns with 12 cells inside its border.
	let mut ui = Ui::new(14, 16, quiet());
	ui.leader('n');
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone()]);
	ui.app
		.update(Event::Player(player::Event::Track(0)), ui.now);
	let value = |text: &str| Value {
		text: text.into(),
		locked: None,
	};
	let sheet = Tags {
		path: a,
		fields: [
			"jane doe",
			"converge",
			"jane doe (album)",
			"converge (band)",
			"12/12",
			"1",
			"2001",
			"",
			"",
			"loud",
		]
		.map(value),
		format: "mp3, ID3v2.3".into(),
		length: Duration::from_secs(694),
		..Tags::default()
	};
	ui.app.update(Event::Sheet(Box::new(sheet)), ui.now);
	ui.draw();

	// A row has 10 cells after its bar. The labels take half of them, so a
	// longer label is cut as a value is, and every value keeps three cells.
	let row = |text: &str| format!("│{text:12}│");
	let page = [
		"a.mp3",
		"┃ title  ja…",
		"┃ arti…  co…",
		"┃ album  ja…",
		"┃ albu…  co…",
		"┃ track  12…",
		"┃ disc   1",
		"┃ date   20…",
		"┃ genre",
		"┃ comp…",
		"┃ comm…  lo…",
		"┃ form…  mp…",
		"┃ leng…  11…",
	]
	.map(row);
	assert_eq!(ui.rows()[1..14], page);
	// An open field with no unsaved edit shows the end of its value and the
	// cursor. An unsaved value keeps one cell in this pane, and the ellipsis
	// fills it.
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], row("┃ title  oe▏"));
	ui.key('x');
	assert_eq!(ui.rows()[2], row("┃ title  ex▏"));
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], row("┃ title  … *"));
	ui.key('u');

	// The widest label is `album artist`, 12 cells. At 28 columns half of a
	// row's cells hold it, and the labels are whole. One column fewer cuts it.
	ui.resize(28, 16);
	assert_eq!(ui.rows()[5], "│┃ album artist  converge …│");
	ui.resize(27, 16);
	assert_eq!(ui.rows()[5], "│┃ album arti…  converge …│");
}

/// The smallest pane, 14 columns, on the tag screen of `a.mp3`, whose title
/// is `jane doe`.
fn narrow_tags(test: &str, settings: Settings, locked: Option<&str>) -> Ui {
	let (music, _) = folders(test, &[]);
	let a = music.join("a.mp3");
	let mut ui = Ui::new(14, 16, settings);
	ui.leader('n');
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone()]);
	ui.app
		.update(Event::Player(player::Event::Track(0)), ui.now);
	let mut sheet = Tags {
		path: a,
		locked: locked.map(String::from),
		..Tags::default()
	};
	sheet.fields[Field::Title as usize].text = "jane doe".into();
	ui.app.update(Event::Sheet(Box::new(sheet)), ui.now);
	ui.draw();
	ui
}

#[test]
fn narrow_marker_padded() {
	let settings = Settings {
		pane: Pane { padding: 1 },
		..quiet()
	};
	let mut ui = narrow_tags("narrow_marker_padded", settings, None);
	ui.code(KeyCode::Enter);
	ui.key('x');
	ui.code(KeyCode::Enter);
	// A row has 8 cells after its bar: 4 for the label, 2 before the value,
	// and 2 for the marker. The unsaved value has none, and a cut with no
	// room draws nothing, so the marker ends the row.
	assert_eq!(ui.rows()[3], "│ ┃ tit…   * │");
}

#[test]
fn narrow_open_edited() {
	let mut ui = narrow_tags("narrow_open_edited", quiet(), None);
	let row = |text: &str| format!("│{text:12}│");
	ui.code(KeyCode::Enter);
	ui.key('y');
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], row("┃ title  … *"));
	// The marker would leave the open value one cell, which holds the cursor
	// and nothing typed. So the marker steps aside while the field is open,
	// and comes back when it closes.
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], row("┃ title  ey▏"));
	ui.key('e');
	ui.key('x');
	assert_eq!(ui.rows()[2], row("┃ title  ex▏"));
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], row("┃ title  … *"));
	// One column more leaves the open value two cells beside the marker,
	// room for a typed character and the cursor, so the marker stays.
	ui.resize(15, 16);
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], "│┃ title  x▏ *│");
}

#[test]
fn narrow_open_wide() {
	let mut ui = narrow_tags("narrow_open_wide", quiet(), None);
	ui.resize(15, 16);
	ui.code(KeyCode::Enter);
	for _ in 0..8 {
		ui.code(KeyCode::Backspace);
	}
	ui.key('日');
	ui.key('本');
	ui.code(KeyCode::Enter);
	// A character of two cells and the cursor need three. Beside the marker
	// the open value has two at 15 and 16 columns, so the marker steps aside
	// and what is typed shows. A wide character's second cell reads as a
	// space here.
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], "│┃ title  本 ▏ │");
	ui.key('語');
	assert_eq!(ui.rows()[2], "│┃ title  語 ▏ │");
	ui.resize(16, 16);
	assert_eq!(ui.rows()[2], "│┃ title   語 ▏ │");
	// At 17 columns the value has its three cells, and the marker stays.
	ui.resize(17, 16);
	assert_eq!(ui.rows()[2], "│┃ title   語 ▏ *│");
}

#[test]
fn narrow_open_mark() {
	let mut ui = narrow_tags("narrow_open_mark", quiet(), None);
	ui.code(KeyCode::Enter);
	ui.key('\u{301}');
	ui.code(KeyCode::Enter);
	// A combining mark takes no cell and draws on the `e` before it, so `e`
	// is the character the open value has to show. Beside the marker the
	// value has one cell, which holds the cursor alone, so the marker steps
	// aside.
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], "│┃ title  oe\u{301}▏│");
	// A voiced sound mark takes no cell either, and the `か` under it takes
	// two. With the cursor that is three, and beside the marker the value
	// has two at 15 columns.
	ui.key('か');
	ui.key('\u{3099}');
	ui.resize(15, 16);
	assert_eq!(ui.rows()[2], "│┃ title  e\u{301}か\u{3099} ▏│");
}

#[test]
fn narrow_readonly_name() {
	let mut ui = narrow_tags("narrow_readonly_name", quiet(), Some(TWO_TAGS));
	// Beside `read-only` the name would have one cell, and the ellipsis
	// would take it. Line 1 holds the name alone.
	assert_eq!(ui.rows()[1], "│a.mp3       │");
	// One column more shows a character of the name, and `read-only` is back.
	ui.resize(15, 16);
	assert_eq!(ui.rows()[1], "│a…  read-only│");
	ui.resize(20, 16);
	assert_eq!(ui.rows()[1], "│a.mp3  read-only  │");
}

#[test]
fn narrow_cut_zero() {
	let (_, lists) = folders("narrow_cut_zero", &[("mix", &["a.mp3"])]);
	let settings = Settings {
		pane: Pane { padding: 2 },
		library: config::Library {
			path: None,
			playlists: Some(lists),
			defaulted: false,
		},
		..quiet()
	};
	let (mut ui, _) = browsing(14, 16, settings);
	ui.code(KeyCode::Enter);
	// The header has 8 cells, and the back mark and `Esc` take them all. The
	// list's name has none, and draws nothing.
	assert_eq!(ui.rows()[3], "│  ‹   Esc   │");
	// An ellipsis of three cells doesn't fit one cell or two, so nothing is
	// drawn there either. Three cells hold the name whole.
	ui.app.settings.symbols.ellipsis = "...".into();
	for (width, header) in [
		(15, "│  ‹   Esc    │"),
		(16, "│  ‹   Esc     │"),
		(17, "│  ‹ mix  Esc   │"),
	] {
		ui.resize(width, 16);
		assert_eq!(ui.rows()[3], header);
	}
}

#[test]
fn held_bad_value() {
	let (music, _) = folders("held_bad_value", &[]);
	let a = music.join("a.mp3");
	let mut ui = Ui::new(
		61,
		19,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			..quiet()
		},
	);
	ui.leader('n');
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone()]);
	ui.app
		.update(Event::Player(player::Event::Track(0)), ui.now);
	// The file's own track is no number. A side of a record is numbered so.
	let mut sheet = Tags {
		path: a,
		..Tags::default()
	};
	sheet.fields[Field::Track as usize].text = "A1".into();
	ui.app.update(Event::Sheet(Box::new(sheet)), ui.now);
	for _ in 0..4 {
		ui.key('j');
	}
	let row = |text: &str| format!("│{text:59}│");
	let plain = ui.rows();
	assert_eq!(plain[6], row("┃ track         A1"));

	// Enter on the open field with the value the file holds is no edit. The
	// value isn't checked, so the field closes with no alert and no marker.
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[6], row("┃ track         A1▏"));
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows(), plain);

	// A value that differs is still checked, and a bad one stays open.
	ui.code(KeyCode::Enter);
	ui.key('x');
	ui.code(KeyCode::Enter);
	assert!(ui.rows()[17].contains(&format!("│ track: {NUMBER} │")));
	assert_eq!(ui.rows()[6], row("┃ track         A1x▏"));
	ui.wait(3000);
	// With the `x` gone it is the file's value again, and the field closes.
	ui.code(KeyCode::Backspace);
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows(), plain);

	// The file's value typed back over an unsaved edit takes the edit away.
	ui.code(KeyCode::Enter);
	ui.code(KeyCode::Backspace);
	ui.code(KeyCode::Backspace);
	ui.key('7');
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[6], row("┃ track         7 *"));
	ui.code(KeyCode::Enter);
	ui.code(KeyCode::Backspace);
	ui.key('A');
	ui.key('1');
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows(), plain);
}

#[test]
fn stale_tag_answer() {
	let (music, _) = folders("stale_tag_answer", &[]);
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| music.join(name));
	// `a` is a real mp3 with an ID3v2.4 tag built here byte by byte, and `b`
	// is the audio alone.
	let audio = fs::read(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/tests/fixtures/quiet.mp3"
	))
	.unwrap();
	let frames = [
		text_frame("TIT2", "jane doe"),
		text_frame("TPE1", "converge"),
	]
	.concat();
	assert!(frames.len() < 128);
	let header = [b"ID3\x04\x00\x00\x00\x00\x00", &[frames.len() as u8][..]].concat();
	fs::write(&a, [&header[..], &frames, &audio].concat()).unwrap();
	fs::write(&b, &audio).unwrap();

	let mut ui = Ui::new(
		61,
		19,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			..quiet()
		},
	);
	ui.leader('n');
	// The test holds the far ends of the tag worker's two channels. It reads
	// what `app` sent, and it answers as the worker does, with a read of the
	// file as it is when the answer is made.
	let (worker, asked) = mpsc::channel();
	ui.app.tag(worker);
	let (worker, wanted) = mpsc::channel();
	ui.app.sheet(worker);
	let asked = || asked.try_iter().collect::<Vec<PathBuf>>();
	let wanted = || wanted.try_iter().collect::<Vec<PathBuf>>();
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone(), b.clone()]);
	let hear = |ui: &mut Ui, event| {
		ui.app.update(event, ui.now);
		ui.draw();
	};
	let row = |text: &str| format!("│{text:59}│");
	hear(&mut ui, Event::Player(player::Event::Track(0)));
	assert_eq!((wanted(), asked()), (vec![a.clone()], vec![a.clone()]));
	// The worker's two answers for `a`, read before any save.
	let (track, sheet) = (Track::read(&a), Tags::read(&a));
	hear(&mut ui, Event::Tags(track.clone()));
	hear(&mut ui, Event::Sheet(Box::new(sheet.clone())));
	assert_eq!(ui.rows()[2], row("┃ title         jane doe"));
	let retitle = |ui: &mut Ui, end: char| {
		ui.code(KeyCode::Enter);
		ui.key(end);
		ui.code(KeyCode::Enter);
	};

	// A save that fails sends the worker nothing. Here the file is away while
	// `w` is pressed.
	retitle(&mut ui, '2');
	let away = music.join("away.mp3");
	fs::rename(&a, &away).unwrap();
	ui.key('w');
	assert!(ui.rows()[17].contains(&format!("│ {NO_FILE}: a.mp3 │")));
	fs::rename(&away, &a).unwrap();
	assert_eq!((wanted(), asked()), (vec![], vec![]));
	ui.wait(3000);

	// A save that works sends the file's path on both channels, because `a`
	// is the current track.
	ui.key('w');
	assert_eq!(text_of(&a, "TIT2").as_deref(), Some("jane doe2"));
	let (full, paths) = (wanted(), asked());
	assert_eq!((&full, &paths), (&vec![a.clone()], &vec![a.clone()]));
	// The two answers read before the save arrive after it. The worker then
	// answers each path it was sent, so the screens end on the saved values.
	hear(&mut ui, Event::Tags(track));
	hear(&mut ui, Event::Sheet(Box::new(sheet)));
	for path in &paths {
		hear(&mut ui, Event::Tags(Track::read(path)));
	}
	for path in &full {
		hear(&mut ui, Event::Sheet(Box::new(Tags::read(path))));
	}
	assert_eq!(ui.rows()[2], row("┃ title         jane doe2"));
	ui.leader('p');
	assert_eq!(ui.rows()[1], row("converge jane doe2"));
	ui.leader('n');

	// The pane stays on `a` while it has an unsaved edit. Saved once `b` is
	// current, the path goes on the first channel alone, because the full
	// tags are read for the current track only.
	retitle(&mut ui, '3');
	hear(&mut ui, Event::Player(player::Event::Track(1)));
	assert_eq!((wanted(), asked()), (vec![b.clone()], vec![b]));
	ui.key('w');
	assert_eq!(text_of(&a, "TIT2").as_deref(), Some("jane doe23"));
	assert_eq!((wanted(), asked()), (vec![], vec![a]));
}

#[test]
fn alert_named_like_field() {
	let (music, _) = folders("alert_named_like_field", &[]);
	// The file's whole name is a field's label. It is a real mp3 with an
	// ID3v2.4 tag built here byte by byte, and the tag holds the title alone.
	let file = music.join("title");
	let audio = fs::read(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/tests/fixtures/quiet.mp3"
	))
	.unwrap();
	let write = |title: &str| {
		let frame = text_frame("TIT2", title);
		let header = [b"ID3\x04\x00\x00\x00\x00\x00", &[frame.len() as u8][..]].concat();
		fs::write(&file, [&header[..], &frame, &audio].concat()).unwrap();
	};
	write("one");

	let mut ui = Ui::new(
		61,
		19,
		Settings {
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			..quiet()
		},
	);
	ui.leader('n');
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![file.clone()]);
	ui.app
		.update(Event::Player(player::Event::Track(0)), ui.now);
	ui.app
		.update(Event::Sheet(Box::new(Tags::read(&file))), ui.now);
	ui.draw();
	let row = |text: &str| format!("│{text:59}│");
	assert_eq!(ui.rows()[1..3], ["title", "┃ title         one"].map(row));
	// An edit of the title waits in the pane.
	ui.code(KeyCode::Enter);
	ui.key('2');
	ui.code(KeyCode::Enter);
	assert_eq!(ui.rows()[2], row("┃ title         one2 *"));

	// Behind the pane the file's title gains a second value.
	// ID3v2.4.0-frames §4.2, Text information frames: $00 separates the
	// values. The save then refuses the one value, and the alert has the
	// field's label in front of the reason, though the label is also the
	// file's name.
	write("one\0two");
	ui.key('w');
	let alert = format!("│ title: {SEVERAL} │");
	assert!(ui.rows()[17].contains(&alert), "{}", ui.rows()[17]);
	ui.wait(3000);
	// An error of the file's own has the reason in front and the name after
	// it. Here the file is away while `w` is pressed.
	fs::rename(&file, music.join("away")).unwrap();
	ui.key('w');
	let alert = format!("│ {NO_FILE}: title │");
	assert!(ui.rows()[17].contains(&alert), "{}", ui.rows()[17]);
}

#[test]
fn paste_separators() {
	let (_, lists) = folders("paste_separators", &[]);
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	let row = |text: &str| format!("│{text:59}│");
	// U+2028 is Unicode's line separator and U+2029 its paragraph separator.
	// In a paste each is a line break. One at either end is dropped, and a
	// run of them, with a line feed among them, is one space.
	ui.key('n');
	let text = "\u{2028}a\u{2028}b\u{2029}\n\u{2028}c\u{2029}";
	ui.app.update(Event::Paste(text.into()), ui.now);
	ui.draw();
	assert_eq!(ui.rows()[1], row("name: a b c▏"));
	// The name holds two spaces and neither separator, so the new list's
	// file has exactly that name.
	ui.code(KeyCode::Enter);
	assert!(lists.join("a b c.m3u8").exists());
}

#[test]
fn typed_control() {
	let (_, lists) = folders("typed_control", &[("ab", &[]), ("cd", &[])]);
	let (mut ui, _) = browsing(
		61,
		9,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists.clone()),
				defaulted: false,
			},
			..quiet()
		},
	);
	let row = |text: &str| format!("│{text:59}│");
	// A key that reports a control character as the character it types:
	// bell, escape, tab, delete, and next line, which is a C1 control.
	let controls = |ui: &mut Ui| {
		for c in ['\u{7}', '\u{1b}', '\t', '\u{7f}', '\u{85}'] {
			ui.key(c);
		}
	};

	// The find takes none of them, so it holds the two letters alone and
	// still shows the list `ab`.
	ui.key('/');
	ui.key('a');
	controls(&mut ui);
	ui.key('b');
	assert_eq!(ui.rows()[1], row("find: ab  1 of 2"));
	ui.code(KeyCode::Esc);
	// A name takes none either, so the new list's file has exactly the two
	// letters typed.
	ui.key('n');
	ui.key('x');
	controls(&mut ui);
	ui.key('y');
	assert_eq!(ui.rows()[1], row("name: xy▏"));
	ui.code(KeyCode::Enter);
	assert!(lists.join("xy.m3u8").exists());
}

#[test]
fn border_config() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("border_config");
	fs::create_dir_all(&dir).unwrap();
	let read = |text: &str| {
		let file = dir.join("settings.toml");
		fs::write(&file, text).unwrap();
		config::read(&file, true).map(|settings| settings.border)
	};

	// Each of the fourteen keys lands in its own field.
	let set = r#"
[border]
always = true
horizontal = "═"
vertical = "║"
horizontal_dash = "┅"
vertical_dash = "┇"
top_left = "╔"
top_right = "╗"
bottom_left = "╚"
bottom_right = "╝"
tee_top = "╦"
tee_bottom = "╩"
tee_left = "╠"
tee_right = "╣"
cross = "╬"
"#;
	assert_eq!(
		read(set).unwrap(),
		Border {
			always: true,
			horizontal: '═',
			vertical: '║',
			horizontal_dash: '┅',
			vertical_dash: '┇',
			top_left: '╔',
			top_right: '╗',
			bottom_left: '╚',
			bottom_right: '╝',
			tee_top: '╦',
			tee_bottom: '╩',
			tee_left: '╠',
			tee_right: '╣',
			cross: '╬',
		}
	);

	// A file with no `[border]` table leaves the borders off and the glyphs
	// at their defaults.
	assert_eq!(
		read("[pane]\npadding = 1\n").unwrap(),
		Border {
			always: false,
			horizontal: '─',
			vertical: '│',
			horizontal_dash: '┄',
			vertical_dash: '┆',
			top_left: '┌',
			top_right: '┐',
			bottom_left: '└',
			bottom_right: '┘',
			tee_top: '┬',
			tee_bottom: '┴',
			tee_left: '├',
			tee_right: '┤',
			cross: '┼',
		}
	);

	// An unknown key is an error, and so is a glyph that is empty or longer
	// than one character. Each fault sits on line 2.
	for text in [
		"[border]\ngap = 1\n",
		"[border]\nvertical = \"\"\n",
		"[border]\nvertical = \"││\"\n",
	] {
		let err = read(text).unwrap_err().to_string();
		assert!(err.contains("line 2"), "line 2 is missing from: {err}");
	}
}

#[test]
fn borders_off() {
	// The `[border]` table is the default one, so `always` is off.
	let settings = |enabled| Settings {
		colors: loud(),
		alert: Alert {
			duration_ms: 0,
			..Alert::default()
		},
		animation: Animation {
			enabled,
			..Animation::default()
		},
		..Settings::default()
	};
	let colors = loud();
	let one = [
		"                               ",
		" now playing                   ",
		"                               ",
		"                               ",
		"                               ",
		"                               ",
		"                               ",
	];
	let two = [
		"                               ",
		" now playing    now playing    ",
		"                               ",
		"                               ",
		"                               ",
		"                               ",
		"                               ",
	];

	// Normal mode draws no border, with one pane and with two.
	let mut ui = Ui::new(31, 7, settings(true));
	assert_eq!(ui.rows(), one);
	ui.leader('v');
	assert_eq!(ui.rows(), two);

	// The content sits in the cells it has with `always = true`.
	let mut twin = Ui::new(
		31,
		7,
		Settings {
			border: bordered(),
			..settings(true)
		},
	);
	twin.leader('v');
	assert_eq!(twin.rows()[1].replace('│', " "), two[1]);

	// Every other mode draws the focused pane's rectangle and no other
	// border cell. The right pane has the focus. Its left corners stay
	// corners beside the neighbour, every cell of it has the focus color,
	// and all four edges carry the dashes.
	let right = Rect::new(15, 0, 16, 7);
	for mode in ['f', 'r', 'm'] {
		ui.leader(mode);
		assert_eq!(
			ui.rows(),
			[
				"               ┌┄─────┄────┄──┐",
				" now playing   ┆now playing   ┆",
				"               │              │",
				"               │              │",
				"               │              │",
				"               │              │",
				"               └┄─────┄────┄──┘",
			],
			"after the leader and {mode}"
		);
		assert_border_colors(&ui, &[right], right, colors.border, colors.border_focus);
	}

	// A step of the clock moves the dashes one cell right along the top and
	// bottom, and one row down the sides.
	ui.wait(100);
	assert_eq!(
		ui.rows(),
		[
			"               ┌─┄─────┄────┄─┐",
			" now playing   │now playing   │",
			"               ┆              ┆",
			"               │              │",
			"               │              │",
			"               │              │",
			"               └─┄─────┄────┄─┘",
		]
	);

	// Back in normal mode the border is gone.
	ui.code(KeyCode::Esc);
	assert_eq!(ui.rows(), two);

	// With the animation off the rectangle has no dash.
	let mut ui = Ui::new(31, 7, settings(false));
	ui.leader('v');
	ui.leader('f');
	ui.wait(100);
	assert_eq!(
		ui.rows(),
		[
			"               ┌──────────────┐",
			" now playing   │now playing   │",
			"               │              │",
			"               │              │",
			"               │              │",
			"               │              │",
			"               └──────────────┘",
		]
	);
}

#[test]
fn border_glyphs() {
	// Thirteen different glyphs. The alert and the animation are on.
	let double = Border {
		always: true,
		horizontal: '═',
		vertical: '║',
		horizontal_dash: '┅',
		vertical_dash: '┇',
		top_left: '╔',
		top_right: '╗',
		bottom_left: '╚',
		bottom_right: '╝',
		tee_top: '╦',
		tee_bottom: '╩',
		tee_left: '╠',
		tee_right: '╣',
		cross: '╬',
	};
	let mut ui = Ui::new(
		31,
		9,
		Settings {
			border: double,
			..Settings::default()
		},
	);

	// Two panes over two, so the frame holds a cross and all four tees. The
	// focus ends on the bottom-left pane. Each cell takes the glyph for the
	// directions its lines leave it in.
	ui.leader('v');
	ui.leader('s');
	ui.leader('f');
	ui.key('h');
	ui.code(KeyCode::Esc);
	ui.leader('s');
	assert_eq!(
		ui.rows(),
		[
			"╔══════════════╦══════════════╗",
			"║now playing   ║now playing   ║",
			"║              ║              ║",
			"║              ║              ║",
			"╠══════════════╬══════════════╣",
			"║now playing   ║now playing   ║",
			"║              ║              ║",
			"║              ║              ║",
			"╚══════════════╩══════════════╝",
		]
	);

	// In focus mode the focused pane's top and bottom edges take
	// `horizontal_dash` and its sides take `vertical_dash`, on the pattern.
	// Its corner, its tees, and the cross stay whole. The alert box draws
	// with the same lines and corners, and it takes a tee where the frame's
	// right line and the bottom-right pane's bottom line end at it.
	ui.leader('f');
	assert_eq!(
		ui.rows(),
		[
			"╔══════════════╦══════════════╗",
			"║now playing   ║now playing   ║",
			"║              ║              ║",
			"║              ║              ║",
			"╠┅═════┅════┅══╬══════════════╣",
			"┇now playing   ┇now playing   ║",
			"║              ║ ╔════════════╣",
			"║              ║ ║ focus mode ║",
			"╚┅═════┅════┅══╩═╩════════════╝",
		]
	);

	// xero's shade set, where the corners and the lines share a glyph. The
	// corners keep it while the dashes run.
	let shade = Border {
		always: true,
		horizontal: '▒',
		vertical: '▒',
		horizontal_dash: '░',
		vertical_dash: '░',
		top_left: '▒',
		top_right: '▒',
		bottom_left: '▒',
		bottom_right: '▒',
		..Border::default()
	};
	let mut ui = Ui::new(
		16,
		5,
		Settings {
			border: shade,
			alert: Alert {
				duration_ms: 0,
				..Alert::default()
			},
			..Settings::default()
		},
	);
	ui.leader('f');
	assert_eq!(
		ui.rows(),
		[
			"▒░▒▒▒▒▒░▒▒▒▒░▒▒▒",
			"░now playing   ░",
			"▒              ▒",
			"▒              ▒",
			"▒░▒▒▒▒▒░▒▒▒▒░▒▒▒",
		]
	);
}

// Each table of the settings and its keys, in the order the code declares
// them.
type Seen = Vec<(&'static str, &'static [&'static str])>;

/// A deserializer with no input. serde's derive hands `deserialize_struct`
/// the field names of a settings type, and this records them. So the list
/// comes from the code, and it holds a key whose default is unset, which a
/// serialized `Settings::default()` would leave out.
struct Probe<'a> {
	seen: &'a mut Seen,
	table: Option<&'static str>,
}

struct Keys<'a> {
	seen: &'a mut Seen,
	left: std::slice::Iter<'static, &'static str>,
	table: Option<&'static str>,
}

impl<'de> MapAccess<'de> for Keys<'_> {
	type Error = de::value::Error;

	fn next_key_seed<K: DeserializeSeed<'de>>(
		&mut self,
		seed: K,
	) -> Result<Option<K::Value>, Self::Error> {
		self.table = self.left.next().copied();
		self.table
			.map(|table| seed.deserialize(table.into_deserializer()))
			.transpose()
	}

	fn next_value_seed<V: DeserializeSeed<'de>>(
		&mut self,
		seed: V,
	) -> Result<V::Value, Self::Error> {
		seed.deserialize(Probe {
			seen: self.seen,
			table: self.table,
		})
	}
}

impl<'de> Deserializer<'de> for Probe<'_> {
	type Error = de::value::Error;

	// A table that is no struct has no field list to record.
	fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
		Err(de::Error::custom(format!("{:?} is no struct", self.table)))
	}

	fn deserialize_struct<V: Visitor<'de>>(
		self,
		_: &'static str,
		fields: &'static [&'static str],
		visitor: V,
	) -> Result<V::Value, Self::Error> {
		// The root gives a probe for each table. A table records its keys
		// and gives none of them, so serde fills it with its defaults.
		let left: &[&str] = match self.table {
			Some(table) => {
				self.seen.push((table, fields));
				&[]
			}
			None => fields,
		};
		visitor.visit_map(Keys {
			seen: self.seen,
			left: left.iter(),
			table: None,
		})
	}

	forward_to_deserialize_any! {
		bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
		byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct map
		enum identifier ignored_any
	}
}

#[test]
fn example_config() {
	// Read when the test runs and not when it is built, so an edit to the
	// file needs no rebuild.
	let path = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/settings.toml"));
	assert_eq!(config::read(path, true).unwrap(), Settings::default());

	let mut code = Seen::new();
	Settings::deserialize(Probe {
		seen: &mut code,
		table: None,
	})
	.unwrap();
	let code: Vec<_> = code.iter().map(|(t, keys)| (*t, keys.to_vec())).collect();

	// A key is `key = value` at the start of a line, and a key whose default
	// is unset is `# key = value`. No other comment in the file has that
	// shape. The key is a bare key of the TOML specification, Keys, which
	// holds only ASCII letters, digits, underscores, and hyphens.
	let text = fs::read_to_string(path).unwrap();
	let mut file: Vec<(&str, Vec<&str>)> = vec![];
	let mut commented = vec![];
	for line in text.lines() {
		if let Some(table) = line.strip_prefix('[') {
			file.push((table.trim_end_matches(']'), vec![]));
		} else if let Some((key, _)) = line.strip_prefix("# ").unwrap_or(line).split_once(" = ")
			&& key
				.bytes()
				.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
		{
			let table = file.last_mut().expect("a key above the first table");
			table.1.push(key);
			if line.starts_with('#') {
				commented.push((table.0, key));
			}
		}
	}
	// Every table and key of the code, in the code's order, and no other.
	assert_eq!(file, code);

	// A key is commented out when its default is unset, and only then. The
	// code says which keys those are. Here serde gets one key with no value.
	// An `Option` takes that as `None`, and a type that needs a value refuses
	// it. The key's default is unset when the load gives the defaults.
	let unset = |table: &'static str, key: &'static str| {
		let key = MapDeserializer::<_, de::value::Error>::new([(key, ())].into_iter());
		let table = MapDeserializer::<_, de::value::Error>::new([(table, key)].into_iter());
		Settings::deserialize(table).is_ok_and(|set| set == Settings::default())
	};
	let unset: Vec<_> = code
		.iter()
		.flat_map(|(table, keys)| keys.iter().map(move |key| (*table, *key)))
		.filter(|(table, key)| unset(table, key))
		.collect();
	assert_eq!(commented, unset);
}

#[test]
fn art_config() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("art_config");
	fs::create_dir_all(&dir).unwrap();
	let read = |text: &str| {
		let file = dir.join("settings.toml");
		fs::write(&file, text).unwrap();
		config::read(&file, true).map(|settings| settings.art)
	};
	let defaults = config::Art {
		style: art::Style::Half,
		cell_aspect: 0.5,
		colors: Depth::Truecolor,
	};

	// A file with no `[art]` table takes the three defaults, and so does an
	// empty table.
	assert_eq!(read("[pane]\npadding = 1\n").unwrap(), defaults);
	assert_eq!(read("[art]\n").unwrap(), defaults);

	// Each of the three keys lands in its own field. `256` is a string.
	let set = "[art]\nstyle = \"octant\"\ncell_aspect = 0.45\ncolors = \"256\"\n";
	assert_eq!(
		read(set).unwrap(),
		config::Art {
			style: art::Style::Octant,
			cell_aspect: 0.45,
			colors: Depth::Indexed,
		}
	);
	// A whole number is a cell aspect too.
	assert_eq!(read("[art]\ncell_aspect = 1\n").unwrap().cell_aspect, 1.0);

	// Every style loads under the name the alert shows for it.
	for style in art::Style::ALL {
		let text = format!("[art]\nstyle = \"{}\"\n", style.name());
		assert_eq!(read(&text).unwrap().style, style);
	}
	let names = art::Style::ALL.map(art::Style::name);
	assert_eq!(
		names,
		["half", "quadrant", "sextant", "octant", "braille", "ascii"]
	);
	assert_eq!(read("[art]\ncolors = \"truecolor\"\n").unwrap(), defaults);

	// An unknown style, an unknown color depth, a cell aspect that is zero,
	// negative, or not finite, and an unknown key are each an error. Each
	// fault sits on line 2.
	for text in [
		"[art]\nstyle = \"quad\"\n",
		"[art]\nstyle = \"Half\"\n",
		"[art]\ncolors = \"16\"\n",
		"[art]\ncolors = 256\n",
		"[art]\ncell_aspect = 0.0\n",
		"[art]\ncell_aspect = 0\n",
		"[art]\ncell_aspect = -0.5\n",
		"[art]\ncell_aspect = inf\n",
		"[art]\ncell_aspect = -inf\n",
		"[art]\ncell_aspect = nan\n",
		"[art]\ncell_aspect = \"0.5\"\n",
		"[art]\ndither = true\n",
	] {
		let err = read(text).unwrap_err().to_string();
		assert!(err.contains("line 2"), "line 2 is missing from: {err}");
	}
}

/// The bytes of one of the album art fixtures.
fn cover_file(name: &str) -> Vec<u8> {
	let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/art"));
	fs::read(dir.join(name)).unwrap()
}

// PNG Specification §5.5, CRC algorithm. The check starts at all ones and is
// inverted at the end. The constant is the polynomial with its bits
// reversed, as Annex D, Sample CRC implementation, has it.
fn crc(bytes: &[u8]) -> u32 {
	let mut crc = !0u32;
	for byte in bytes {
		crc ^= u32::from(*byte);
		for _ in 0..8 {
			crc = (crc >> 1) ^ (0xedb8_8320 * (crc & 1));
		}
	}
	!crc
}

/// A gray PNG of one row, built here byte by byte, so a test can have a
/// cover of any width with no file for it.
fn gray_png(row: &[u8]) -> Vec<u8> {
	// PNG Specification §5.3, Chunk layout. A chunk is the length of its
	// data, its type, the data, and a CRC of the type and the data.
	let chunk = |kind: &[u8; 4], data: &[u8]| {
		let checked = [&kind[..], data].concat();
		let length = u32::try_from(data.len()).unwrap().to_be_bytes();
		[&length[..], &checked, &crc(&checked).to_be_bytes()].concat()
	};
	// PNG Specification §11.2.1, IHDR Image header. The width, the height,
	// 8 bits to a sample, color type 0 for gray, and three zeros for the
	// compression, the filter, and no interlace.
	let width = u32::try_from(row.len()).unwrap().to_be_bytes();
	let header = [&width[..], &1u32.to_be_bytes(), &[8, 0, 0, 0, 0]].concat();
	// PNG Specification §9.2, Filter types for filter method 0. A row starts
	// with its filter type, and 0 leaves the row as it is.
	let line = [&[0][..], row].concat();
	// RFC 1950 §2.2, Data format. Two header bytes that are a multiple of
	// 31 as one number, the deflate data, and an Adler-32 of the line.
	let (mut low, mut high) = (1u32, 0u32);
	for byte in &line {
		low = (low + u32::from(*byte)) % 65521;
		high = (high + low) % 65521;
	}
	// RFC 1951 §3.2.4, Non-compressed blocks. One last block, stored: its
	// length and the complement of that, low byte first, and the bytes.
	let length = u16::try_from(line.len()).unwrap();
	let data = [
		&[0x78, 0x01, 0x01][..],
		&length.to_le_bytes(),
		&(!length).to_le_bytes(),
		&line,
		&(high << 16 | low).to_be_bytes(),
	]
	.concat();
	[
		// PNG Specification §5.2, PNG signature.
		b"\x89PNG\r\n\x1a\n".to_vec(),
		chunk(b"IHDR", &header),
		chunk(b"IDAT", &data),
		chunk(b"IEND", &[]),
	]
	.concat()
}

#[test]
fn art_flow() {
	let dir = common::tmp("art_flow");
	let [a, b, c] = ["a.mp3", "b.mp3", "c.mp3"].map(|name| dir.join(name));
	// Each file is a real mp3 whose tag holds a PNG as its front cover. The
	// third cover is wider than the worker keeps one.
	let wide: Vec<u8> = (0..600).map(|x| (x % 256) as u8).collect();
	common::tagged(&a, "converge", "jane doe", "x", &cover_file("rgb.png"));
	common::tagged(
		&b,
		"converge",
		"the saddest day",
		"x",
		&cover_file("palette.png"),
	);
	common::tagged(&c, "converge", "concubine", "x", &gray_png(&wide));
	let rgb = [
		[255, 0, 0],
		[0, 255, 0],
		[0, 0, 255],
		[10, 20, 30],
		[128; 3],
		[255; 3],
	];
	let palette = [[0; 3], [255; 3], [255, 0, 0], [0, 0, 255]];
	let found = |width, height, data: &[Rgb]| {
		Cover::Found(Arc::new(Pixels::new(width, height, data.to_vec()).unwrap()))
	};

	let mut ui = Ui::new(40, 12, quiet());
	// The test holds the far ends of the tag worker's two channels, and it
	// answers as the worker does, with the call the worker makes.
	let (worker, _asked) = mpsc::channel();
	ui.app.tag(worker);
	let (worker, wanted) = mpsc::channel();
	ui.app.sheet(worker);
	let wanted = || wanted.try_iter().collect::<Vec<PathBuf>>();
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone(), b.clone(), c.clone()]);
	let hear = |ui: &mut Ui, event| {
		ui.app.update(event, ui.now);
		ui.draw();
	};
	assert_eq!(ui.app.shared.cover, Cover::Waiting);

	// A track that becomes current is named to the worker for its full tags,
	// and the worker decodes the cover on that same request. Until it
	// answers there is no cover.
	hear(&mut ui, Event::Player(player::Event::Track(0)));
	assert_eq!(wanted(), vec![a.clone()]);
	assert_eq!(ui.app.shared.cover, Cover::Waiting);
	hear(&mut ui, app::cover(&a));
	assert_eq!(ui.app.shared.cover, found(3, 2, &rgb));

	// The cover goes at once when another track becomes current, and a late
	// answer for the first track doesn't bring it back.
	hear(&mut ui, Event::Player(player::Event::Track(1)));
	assert_eq!(wanted(), vec![b.clone()]);
	assert_eq!(ui.app.shared.cover, Cover::Waiting);
	hear(&mut ui, app::cover(&a));
	assert_eq!(ui.app.shared.cover, Cover::Waiting);
	hear(&mut ui, app::cover(&b));
	assert_eq!(ui.app.shared.cover, found(2, 2, &palette));

	// The same track played again keeps its cover until the answer replaces
	// it.
	hear(&mut ui, Event::Player(player::Event::Track(1)));
	assert_eq!(ui.app.shared.cover, found(2, 2, &palette));

	// A cover wider than the worker keeps one comes back cut to 512 pixels
	// on its longer side.
	hear(&mut ui, Event::Player(player::Event::Track(2)));
	hear(&mut ui, app::cover(&c));
	let grays: Vec<Rgb> = wide.iter().map(|gray| [*gray; 3]).collect();
	let whole = Pixels::new(600, 1, grays).unwrap();
	let Cover::Found(kept) = &ui.app.shared.cover else {
		panic!("no cover: {:?}", ui.app.shared.cover);
	};
	assert_eq!((kept.width(), kept.height()), (512, 1));
	assert_eq!(**kept, whole.shrink(512));

	// A track with no picture, and one whose picture won't decode, each get
	// an answer that holds none.
	let [bare, broken] = ["bare.mp3", "broken.mp3"].map(|name| dir.join(name));
	fs::copy(common::FIXTURE, &bare).unwrap();
	common::tagged(&broken, "converge", "homewrecker", "x", b"\x89PNG stand-in");
	for path in [bare, broken] {
		ui.app.load(mpsc::channel().0, vec![path.clone()]);
		hear(&mut ui, Event::Player(player::Event::Track(0)));
		assert_eq!(ui.app.shared.cover, Cover::Waiting);
		hear(&mut ui, app::cover(&path));
		assert_eq!(ui.app.shared.cover, Cover::Missing);
	}
}

/// A pane on the album art screen, a current track, and `cover` as the
/// worker's answer for it.
fn covered(width: u16, height: u16, settings: Settings, cover: Pixels) -> Ui {
	let mut ui = Ui::new(width, height, settings);
	ui.leader('p');
	ui.app.shared.track = Some(Track {
		path: "a.mp3".into(),
		title: "jane doe".into(),
		..Track::default()
	});
	ui.app.shared.cover = Cover::Found(Arc::new(cover));
	ui.draw();
	ui
}

/// A cover of `width` by `height` pixels, each one the color `of` gives its
/// column and row.
fn picture(width: usize, height: usize, of: impl Fn(usize, usize) -> Rgb) -> Pixels {
	let data = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
	Pixels::new(width, height, data.map(|(x, y)| of(x, y)).collect()).unwrap()
}

fn rgb([r, g, b]: Rgb) -> Color {
	Color::Rgb(r, g, b)
}

/// One cell's glyph, foreground, and background.
type Drawn = (String, Color, Color);

fn drawn(ui: &Ui, x: u16, y: u16) -> Drawn {
	let cell = &ui.term.backend().buffer()[(x, y)];
	(cell.symbol().into(), cell.fg, cell.bg)
}

/// The cells of `area` that hold a glyph or a color, row by row.
fn inked(ui: &Ui, area: Rect) -> Vec<(u16, u16, Drawn)> {
	let blank = (" ".to_string(), Color::Reset, Color::Reset);
	area.positions()
		.map(|p| (p.x, p.y, drawn(ui, p.x, p.y)))
		.filter(|(_, _, cell)| *cell != blank)
		.collect()
}

/// The rectangle that holds every cell of `area` with a glyph or a color.
fn extent(ui: &Ui, area: Rect) -> Rect {
	let cells = inked(ui, area);
	let (xs, ys) = (cells.iter().map(|c| c.0), cells.iter().map(|c| c.1));
	let (left, top) = (xs.clone().min().unwrap(), ys.clone().min().unwrap());
	let (right, bottom) = (xs.max().unwrap(), ys.max().unwrap());
	Rect::new(left, top, right - left + 1, bottom - top + 1)
}

/// A cover of 72 pixels by 72 in white and black stripes. Each stripe is 12
/// rows, the top 3 white and the other 9 black. In a pane with 6 rows the
/// cover is 12 cells by 6, so a cell is one stripe in every style: its 2, 3,
/// or 4 samples down are 6, 4, or 3 rows each.
fn stripes() -> Pixels {
	picture(72, 72, |_, y| [if y % 12 < 3 { 255 } else { 0 }; 3])
}

/// The name of each style and the cell it makes of one stripe, in the order
/// the styles cycle. A sample is the mean of the rows it covers, rounded half
/// up.
fn striped() -> [(&'static str, Drawn); 6] {
	let (white, black) = (rgb([255; 3]), rgb([0; 3]));
	let cell = |glyph: char, fg, bg| (glyph.to_string(), fg, bg);
	[
		// The upper sample is 3 white rows and 3 black, a gray of 128, and
		// the lower one is black. The lower half block has the lower sample
		// as its foreground.
		("half", cell('▄', black, rgb([128; 3]))),
		// The same two grays. The upper two quarters are the foreground,
		// and their block is the upper half.
		("quadrant", cell('▀', rgb([128; 3]), black)),
		// The upper two sixths are 3 white rows and 1 black, a gray of 191.
		// They are sixths 1 and 2. The sextants start at U+1FB00 with sixth
		// 1, then sixth 2, and then the two together.
		("sextant", cell('\u{1FB02}', rgb([191; 3]), black)),
		// The upper two eighths are white. Their octant is one of those that
		// is a character from another block, the upper one quarter block.
		("octant", cell('\u{1FB82}', white, black)),
		// The upper two dots are lit, which are dots 1 and 4 of the braille
		// pattern. A dot has no background.
		("braille", cell('\u{2809}', white, Color::Reset)),
		// The one sample is 3 white rows and 9 black, a gray of 64. Turned
		// over it is 191, and 191 * 64 / 256 is place 47 on the ramp of 64
		// glyphs, counted from 0.
		("ascii", cell('|', rgb([64; 3]), Color::Reset)),
	]
}

#[test]
fn art_screen() {
	// The pane has 20 columns by 6 rows inside its border. On cells half as
	// wide as tall, a cover of 4 pixels by 4 is 12 cells by 6 there, and it
	// sits in the middle with 4 blank columns on each side.
	let color = |x: usize, y: usize| [50 * x as u8 + 5, 50 * y as u8 + 5, 100];
	let ui = covered(22, 8, quiet(), picture(4, 4, color));
	let inner = Rect::new(1, 1, 20, 6);
	assert_eq!(extent(&ui, inner), Rect::new(5, 1, 12, 6));
	// The default style is the half block, with two samples to a cell, one
	// over the other. The 12 samples across and down each read one pixel,
	// three samples to a pixel. So a cell's column is the pixel's column
	// times three, and its two samples are rows `2r` and `2r + 1` of twelve.
	// Two equal samples draw a blank cell in their color. Two that differ
	// draw the lower half block, the lower one as its foreground.
	for row in 0..6 {
		for col in 0..12 {
			let (upper, lower) = (
				color(col / 3, 2 * row / 3),
				color(col / 3, (2 * row + 1) / 3),
			);
			let cell = if upper == lower {
				(" ".to_string(), Color::Reset, rgb(upper))
			} else {
				("▄".to_string(), rgb(lower), rgb(upper))
			};
			let (x, y) = (5 + col as u16, 1 + row as u16);
			assert_eq!(drawn(&ui, x, y), cell, "column {col}, row {row}");
		}
	}
	// Three of those cells, written out.
	let blank = |r, g, b| (" ".to_string(), Color::Reset, Color::Rgb(r, g, b));
	assert_eq!(drawn(&ui, 5, 1), blank(5, 5, 100));
	assert_eq!(drawn(&ui, 16, 6), blank(155, 155, 100));
	assert_eq!(
		drawn(&ui, 8, 2),
		(
			"▄".to_string(),
			Color::Rgb(55, 55, 100),
			Color::Rgb(55, 5, 100)
		)
	);

	// A wide cover is held by the columns. Five pixels by one is 20 cells by
	// 2, and it sits in the middle with 2 blank rows over it and 2 under.
	let ui = covered(22, 8, quiet(), picture(5, 1, |_, _| [9, 80, 200]));
	assert_eq!(extent(&ui, inner), Rect::new(1, 3, 20, 2));
	assert_eq!(drawn(&ui, 1, 3), blank(9, 80, 200));

	// A pane starts in the style `[art] style` names.
	let [_, _, (_, sextant), ..] = striped();
	let settings = Settings {
		art: config::Art {
			style: art::Style::Sextant,
			..config::Art::default()
		},
		..quiet()
	};
	let ui = covered(22, 8, settings, stripes());
	let cells = inked(&ui, inner);
	assert_eq!(extent(&ui, inner), Rect::new(5, 1, 12, 6));
	assert_eq!(cells.len(), 72);
	assert!(cells.iter().all(|(_, _, cell)| *cell == sextant));
}

#[test]
fn art_screen_aspect() {
	// A square cover in a pane of 20 columns by 6 rows. On cells half as
	// wide as tall it is twice as many cells across as down.
	let mut ui = covered(22, 8, quiet(), picture(4, 4, |_, _| [200, 100, 50]));
	let inner = Rect::new(1, 1, 20, 6);
	assert_eq!(extent(&ui, inner), Rect::new(5, 1, 12, 6));
	// On square cells it is as many across as down.
	ui.app.settings.art.cell_aspect = 1.0;
	ui.draw();
	assert_eq!(extent(&ui, inner), Rect::new(8, 1, 6, 6));
	// On cells a quarter as wide as tall it is four times as many across,
	// and the columns hold it at 20 cells by 5.
	ui.app.settings.art.cell_aspect = 0.25;
	ui.draw();
	assert_eq!(extent(&ui, inner), Rect::new(1, 1, 20, 5));

	// A pane that changes size draws the cover again at the new size.
	ui.app.settings.art.cell_aspect = 0.5;
	ui.resize(42, 14);
	assert_eq!(
		extent(&ui, Rect::new(1, 1, 40, 12)),
		Rect::new(9, 1, 24, 12)
	);
}

#[test]
fn art_keys() {
	let settings = Settings {
		border: bordered(),
		animation: Animation {
			enabled: false,
			..Animation::default()
		},
		..Settings::default()
	};
	// Two panes side by side on the album art screen. Each has 21 columns by
	// 6 rows inside its border, so each draws the stripes as 12 cells by 6.
	let mut ui = covered(45, 8, settings, stripes());
	ui.leader('v');
	let (left, right) = (Rect::new(1, 1, 21, 6), Rect::new(23, 1, 21, 6));
	let striped = striped();
	// The style a pane draws in. Every cell of its cover has to be that
	// style's.
	let style = |ui: &Ui, pane: Rect| {
		let cells = inked(ui, pane);
		assert_eq!(cells.len(), 72);
		let found = striped.iter().position(|(_, cell)| *cell == cells[0].2);
		let found = found.unwrap_or_else(|| panic!("no style draws {:?}", cells[0].2));
		assert!(cells.iter().all(|(_, _, cell)| *cell == striped[found].1));
		striped[found].0
	};
	// The alert holds the style's name and nothing else. Its box is in the
	// frame's bottom-right corner, as wide as the name and a blank each
	// side.
	let alert = |ui: &Ui, name: &str| {
		let rows = ui.rows();
		let top = format!("┌{}┤", "─".repeat(name.len() + 2));
		assert!(rows[5].ends_with(&top), "{name}: {}", rows[5]);
		assert!(
			rows[6].ends_with(&format!("│ {name} │")),
			"{name}: {}",
			rows[6]
		);
	};
	assert_eq!((style(&ui, left), style(&ui, right)), ("half", "half"));

	// `m` steps the focused pane through the six styles in order and wraps
	// to the first. The other pane keeps its own style.
	for name in ["quadrant", "sextant", "octant", "braille", "ascii", "half"] {
		ui.key('m');
		alert(&ui, name);
		// The alert covers a corner of the pane until it ends.
		ui.wait(1000);
		assert_eq!((style(&ui, left), style(&ui, right)), ("half", name));
	}
	// `M` steps back and wraps to the last. Some systems report the capital
	// with shift held and some without.
	let back = ["ascii", "braille", "octant", "sextant", "quadrant", "half"];
	for (at, name) in back.into_iter().enumerate() {
		let shift = [KeyModifiers::NONE, KeyModifiers::SHIFT][at % 2];
		ui.press(KeyCode::Char('M'), shift);
		alert(&ui, name);
		ui.wait(1000);
		assert_eq!((style(&ui, left), style(&ui, right)), ("half", name));
	}

	// The left pane steps on its own too.
	ui.key('M');
	ui.leader('f');
	ui.key('h');
	ui.code(KeyCode::Esc);
	ui.key('m');
	alert(&ui, "quadrant");
	ui.wait(1000);
	assert_eq!((style(&ui, left), style(&ui, right)), ("quadrant", "ascii"));

	// A new pane starts in `[art] style`, whatever the pane it came from
	// draws in.
	ui.leader('x');
	assert_eq!(style(&ui, Rect::new(1, 1, 43, 6)), "ascii");
	ui.leader('v');
	assert_eq!((style(&ui, left), style(&ui, right)), ("ascii", "half"));
}

#[test]
fn art_empty() {
	let dir = common::tmp("art_empty");
	// A real mp3 with no tag, and one whose tag holds a picture that is no
	// picture.
	let [bare, broken] = ["bare.mp3", "broken.mp3"].map(|name| dir.join(name));
	fs::copy(common::FIXTURE, &bare).unwrap();
	common::tagged(&broken, "converge", "homewrecker", "x", b"\x89PNG stand-in");

	// The alerts are on, so one for a picture that won't decode would show.
	let settings = Settings {
		border: bordered(),
		..Settings::default()
	};
	let mut ui = Ui::new(22, 8, settings);
	ui.leader('p');
	let text = |text: &str| format!("│{text:20}│");
	// With no track the pane names its screen.
	assert_eq!(ui.rows()[1], text("album art"));
	for path in [bare, broken] {
		ui.app.load(mpsc::channel().0, vec![path.clone()]);
		ui.app
			.update(Event::Player(player::Event::Track(0)), ui.now);
		// The worker's answer, as the worker makes it.
		ui.app.update(app::cover(&path), ui.now);
		ui.draw();
		assert_eq!(ui.app.shared.cover, Cover::Missing);
		assert_eq!(ui.rows()[1], text("no album art"));
		// The rest of the pane is blank, the corner an alert would take
		// included.
		assert_eq!(inked(&ui, Rect::new(1, 2, 20, 5)), []);
	}
}

#[test]
fn art_colors() {
	let depth = |style| Settings {
		art: config::Art {
			style,
			colors: Depth::Indexed,
			..config::Art::default()
		},
		..quiet()
	};
	let inner = Rect::new(1, 1, 20, 6);
	// The entry of xterm's 256 colors nearest this one is 68, which is
	// (95, 135, 215) in the cube.
	let ui = covered(
		22,
		8,
		depth(art::Style::Half),
		picture(4, 4, |_, _| [100, 150, 200]),
	);
	let cells = inked(&ui, inner);
	assert_eq!(cells.len(), 72);
	let cell = (" ".to_string(), Color::Reset, Color::Indexed(68));
	assert!(cells.iter().all(|(_, _, drawn)| *drawn == cell));

	// A cover of many colors, in every style. Each color a cell carries is
	// an entry from 16 to 255 of the 256, and none is RGB.
	let many = |x: usize, y: usize| [(x * 5) as u8, (y * 5) as u8, (x * y % 256) as u8];
	for style in art::Style::ALL {
		let ui = covered(22, 8, depth(style), picture(48, 48, many));
		let cells = inked(&ui, inner);
		let colors: Vec<Color> = cells
			.iter()
			.flat_map(|(_, _, (_, fg, bg))| [*fg, *bg])
			.filter(|color| *color != Color::Reset)
			.collect();
		assert!(colors.len() >= 72, "{style:?}: {}", colors.len());
		for color in colors {
			assert!(
				matches!(color, Color::Indexed(16..=255)),
				"{style:?}: {color:?}"
			);
		}
	}
}

#[test]
fn art_flow_pane() {
	let dir = common::tmp("art_flow_pane");
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| dir.join(name));
	// Two real mp3 files. The first cover is 3 pixels by 2 and the second is
	// 2 by 2, both PNG.
	common::tagged(&a, "converge", "jane doe", "x", &cover_file("rgb.png"));
	common::tagged(
		&b,
		"converge",
		"the saddest day",
		"x",
		&cover_file("palette.png"),
	);

	let mut ui = Ui::new(22, 8, quiet());
	ui.leader('p');
	let inner = Rect::new(1, 1, 20, 6);
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone(), b.clone()]);
	let hear = |ui: &mut Ui, event| {
		ui.app.update(event, ui.now);
		ui.draw();
	};

	// Once the player names a track current, the pane draws nothing until
	// the worker's answer for that track arrives.
	hear(&mut ui, Event::Player(player::Event::Track(0)));
	assert_eq!(inked(&ui, inner), []);
	// Three pixels by two is 18 cells by 6, held by the pane's 6 rows, with
	// one blank column on each side. Its first pixel is red, and its last is
	// white.
	hear(&mut ui, app::cover(&a));
	assert_eq!(extent(&ui, inner), Rect::new(2, 1, 18, 6));
	let blank = |r, g, b| (" ".to_string(), Color::Reset, Color::Rgb(r, g, b));
	assert_eq!(drawn(&ui, 2, 1), blank(255, 0, 0));
	assert_eq!(drawn(&ui, 19, 6), blank(255, 255, 255));

	// The cover is gone at once when the second track becomes current, and
	// a late answer for the first track changes nothing.
	hear(&mut ui, Event::Player(player::Event::Track(1)));
	assert_eq!(inked(&ui, inner), []);
	hear(&mut ui, app::cover(&a));
	assert_eq!(inked(&ui, inner), []);
	// Two pixels by two is 12 cells by 6. Its first pixel is black, and its
	// last is blue.
	hear(&mut ui, app::cover(&b));
	assert_eq!(extent(&ui, inner), Rect::new(5, 1, 12, 6));
	assert_eq!(drawn(&ui, 5, 1), blank(0, 0, 0));
	assert_eq!(drawn(&ui, 16, 6), blank(0, 0, 255));
}

#[test]
fn unread() {
	let dir = common::tmp("unread");
	// A real mp3 whose tag holds a title and a PNG as its front cover.
	let file = dir.join("a.mp3");
	common::tagged(&file, "converge", "jane doe", "x", &cover_file("rgb.png"));

	// The alerts are on, and an error stays up for three seconds.
	let settings = Settings {
		border: bordered(),
		..Settings::default()
	};
	let mut ui = Ui::new(30, 8, settings);
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![file.clone()]);
	let hear = |ui: &mut Ui, events: &[Event]| {
		for event in events {
			ui.app.update(event.clone(), ui.now);
		}
		ui.draw();
	};
	let text = |text: &str| format!("│{text:28}│");
	let alert = "│ can't read: a.mp3 │";

	// The track becomes current, and each reader answers for it.
	hear(&mut ui, &[Event::Player(player::Event::Track(0))]);
	let sheet = Event::Sheet(Box::new(Tags::read(&file)));
	hear(&mut ui, &[sheet, app::cover(&file)]);
	assert_eq!(ui.rows()[1], text("converge jane doe"));
	assert_eq!(ui.app.shared.sheet.as_ref().unwrap().locked, None);
	assert!(matches!(ui.app.shared.cover, Cover::Found(_)));
	assert!(!ui.rows()[6].contains(alert), "{}", ui.rows()[6]);

	// The worker reads the file again, and this time the track's reader
	// panics. The worker's events are the answer for a file that can't be
	// opened and the report, so now playing shows the file's name and the
	// alert names the file.
	hear(&mut ui, &Read::Track.lost(&file));
	assert_eq!(ui.rows()[1], text("a.mp3"));
	assert!(ui.rows()[6].contains(alert), "{}", ui.rows()[6]);
	ui.wait(3000);
	assert!(!ui.rows()[6].contains(alert), "{}", ui.rows()[6]);

	// The reader of the full tags panics. The tag screen gets a file it
	// can't edit, with the reason of a file whose tags can't be read. The
	// alert has named the file since the track started, so it stays down.
	hear(&mut ui, &Read::Sheet.lost(&file));
	let sheet = ui.app.shared.sheet.as_ref().unwrap();
	assert_eq!(
		sheet.locked.as_deref(),
		Some(vibez::model::tags::UNREADABLE)
	);
	assert!(!ui.rows()[6].contains(alert), "{}", ui.rows()[6]);
	ui.wait(3000);

	// The cover's reader panics, and the album art pane says there is no
	// cover.
	ui.leader('p');
	assert!(!ui.rows()[6].contains(alert), "{}", ui.rows()[6]);
	hear(&mut ui, &Read::Cover.lost(&file));
	assert_eq!(ui.app.shared.cover, Cover::Missing);
	assert_eq!(ui.rows()[1], text("no album art"));
	assert!(!ui.rows()[6].contains(alert), "{}", ui.rows()[6]);
}

#[test]
fn unread_once() {
	let dir = common::tmp("unread_once");
	let [a, b] = ["a.mp3", "b.mp3"].map(|name| dir.join(name));
	for file in [&a, &b] {
		common::tagged(file, "converge", "jane doe", "x", &cover_file("rgb.png"));
	}
	// The alerts are on, and an error stays up for three seconds.
	let settings = Settings {
		border: bordered(),
		..Settings::default()
	};
	let mut ui = Ui::new(30, 8, settings);
	let (player, _sent) = mpsc::channel();
	ui.app.load(player, vec![a.clone(), b]);
	let hear = |ui: &mut Ui, events: &[Event]| {
		for event in events {
			ui.app.update(event.clone(), ui.now);
		}
		ui.draw();
	};
	let alert = "│ can't read: a.mp3 │";
	let shown = |ui: &Ui| ui.rows()[6].contains(alert);

	// The track starts, and each of its three readers panics, the track's
	// twice. The alert names the file for the first and stays down for the
	// rest.
	hear(&mut ui, &[Event::Player(player::Event::Track(0))]);
	hear(&mut ui, &Read::Track.lost(&a));
	assert!(shown(&ui), "{}", ui.rows()[6]);
	ui.wait(3000);
	assert!(!shown(&ui), "{}", ui.rows()[6]);
	for read in [Read::Sheet, Read::Cover, Read::Track] {
		hear(&mut ui, &read.lost(&a));
		assert!(!shown(&ui), "{read:?}: {}", ui.rows()[6]);
	}
	// The tag screen still learns why the file can't be edited, and the
	// reason is that of a file whose tags can't be read.
	let sheet = ui.app.shared.sheet.as_ref().unwrap();
	assert_eq!(
		sheet.locked.as_deref(),
		Some(vibez::model::tags::UNREADABLE)
	);

	// Another track starts, and a reader panics on the first file again, as
	// the worker's does when the file sits in a list. The alert names the
	// file once more, and once only.
	hear(&mut ui, &[Event::Player(player::Event::Track(1))]);
	hear(&mut ui, &Read::Track.lost(&a));
	assert!(shown(&ui), "{}", ui.rows()[6]);
	ui.wait(3000);
	hear(&mut ui, &Read::Track.lost(&a));
	assert!(!shown(&ui), "{}", ui.rows()[6]);

	// The same track starting again is a new play, so the alert is back.
	hear(&mut ui, &[Event::Player(player::Event::Track(1))]);
	hear(&mut ui, &Read::Track.lost(&a));
	assert!(shown(&ui), "{}", ui.rows()[6]);
}

/// The name each pane draws on line 1, from left to right.
fn screens(ui: &Ui) -> Vec<String> {
	let row = &ui.rows()[1];
	let names = row.split('│').map(|name| name.trim().to_string());
	names.filter(|name| !name.is_empty()).collect()
}

#[test]
fn listen() {
	// The test holds the far end of the app's player handle.
	let mut ui = Ui::new(61, 9, quiet());
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![]);
	let sent = || sent.try_iter().collect::<Vec<_>>();
	// The first pane shows now playing, so the load asks for no samples.
	assert_eq!(sent(), [Command::Load(vec![])]);

	// A step to a screen that isn't Synesthesia sends nothing. The step that
	// makes a pane the first to show Synesthesia asks the player to listen.
	ui.leader('n');
	ui.leader('n');
	assert_eq!(screens(&ui), ["playlists · 0"]);
	assert_eq!(sent(), []);
	ui.leader('n');
	assert_eq!(screens(&ui), ["synesthesia"]);
	assert_eq!(sent(), [Command::Listen(true)]);

	// A split copies the pane's screen, so two panes show Synesthesia now,
	// and the player has heard of the first already.
	ui.leader('v');
	assert_eq!(screens(&ui), ["synesthesia", "synesthesia"]);
	assert_eq!(sent(), []);
	// One of the two leaves by a screen step and comes back, and then it
	// leaves by a close. The other still shows Synesthesia each time.
	ui.leader('n');
	assert_eq!(screens(&ui), ["synesthesia", "album art"]);
	ui.leader('p');
	ui.leader('x');
	assert_eq!(screens(&ui), ["synesthesia"]);
	assert_eq!(sent(), []);

	// The last one leaves by a screen step, and comes back by one.
	ui.leader('n');
	assert_eq!(screens(&ui), ["album art"]);
	assert_eq!(sent(), [Command::Listen(false)]);
	ui.leader('p');
	assert_eq!(sent(), [Command::Listen(true)]);
	// The only pane stays when it is closed, so nothing changes.
	ui.leader('x');
	assert_eq!(screens(&ui), ["synesthesia"]);
	assert_eq!(sent(), []);

	// The last one leaves by a close. The pane beside it shows album art.
	ui.leader('v');
	ui.leader('n');
	ui.leader('f');
	ui.key('h');
	ui.code(KeyCode::Esc);
	assert_eq!(screens(&ui), ["synesthesia", "album art"]);
	assert_eq!(sent(), []);
	ui.leader('x');
	assert_eq!(screens(&ui), ["album art"]);
	assert_eq!(sent(), [Command::Listen(false)]);
}

/// Sends the app a third of a second of stereo sound as the player's tap
/// sends it, 60 events to a second, with a different chord on each side.
fn play(ui: &mut Ui) {
	let wave = |hz: f64, t: usize| (std::f64::consts::TAU * hz * t as f64 / 44100.0).sin();
	for frame in 0..20 {
		let frames = (frame * 735..(frame + 1) * 735).flat_map(|t| {
			let left = 0.5 * wave(110.0, t) + 0.2 * wave(3000.0, t);
			let right = 0.4 * wave(330.0, t) + 0.1 * wave(7000.0, t);
			[left as f32, right as f32]
		});
		let event = player::Event::Samples {
			rate: 44100,
			channels: 2,
			samples: frames.collect(),
		};
		ui.app.update(Event::Player(event), ui.now);
	}
	ui.draw();
}

/// One cell's glyph, foreground, background, and modifier.
type Lit = (String, Color, Color, Modifier);

/// What the engine makes of the sound the app holds, for `look` in a pane
/// of `area`: every cell, row by row. A color the engine leaves out is the
/// terminal's own.
fn engine(ui: &Ui, look: &Look, area: Rect) -> Vec<Lit> {
	let sound = ui.app.shared.synesthesia.sound();
	let grid = synesthesia::draw(sound, look, area.width.into(), area.height.into());
	let color = |color| match color {
		None => Color::Reset,
		Some(synesthesia::Color::Rgb(color)) => rgb(color),
		Some(synesthesia::Color::Indexed(entry)) => Color::Indexed(entry),
	};
	let lit = |cell: &synesthesia::Cell| {
		let mut modifier = Modifier::empty();
		modifier.set(Modifier::BOLD, cell.bold);
		modifier.set(Modifier::REVERSED, cell.reversed);
		(
			cell.glyph.to_string(),
			color(cell.fg),
			color(cell.bg),
			modifier,
		)
	};
	grid.cells.iter().map(lit).collect()
}

/// Every cell of `area` as the frame holds it, row by row.
fn shown(ui: &Ui, area: Rect) -> Vec<Lit> {
	let buf = ui.term.backend().buffer();
	let lit =
		|cell: &ratatui::buffer::Cell| (cell.symbol().into(), cell.fg, cell.bg, cell.modifier);
	area.positions().map(|p| lit(&buf[(p.x, p.y)])).collect()
}

/// The look `[synesthesia]` gives a pane by default, in `mode`.
fn default_look(mode: synesthesia::Mode) -> Look<'static> {
	// The five stops of sawari-vis's tokyo-night theme.
	const STOPS: [Rgb; 5] = [
		[0x3d, 0x59, 0xa1],
		[0x7a, 0xa2, 0xf7],
		[0x7d, 0xcf, 0xff],
		[0xbb, 0x9a, 0xf7],
		[0xf7, 0x76, 0x8e],
	];
	Look {
		mode,
		style: art::Style::Braille,
		orientation: Orientation::Vertical,
		gradient: &STOPS,
		depth: Depth::Truecolor,
		aspect: 0.5,
	}
}

#[test]
fn synesthesia_draw() {
	// One pane on the Synesthesia screen, 40 columns by 10 rows inside its
	// border.
	let mut ui = Ui::new(42, 12, quiet());
	for _ in 0..3 {
		ui.leader('n');
	}
	let inner = Rect::new(1, 1, 40, 10);
	let idle = format!("│{:40}│", "synesthesia");
	// With no track playing the pane names its screen and draws nothing
	// else. An event that holds no samples is no sound.
	assert_eq!(ui.rows()[1], idle);
	assert_eq!(inked(&ui, Rect::new(1, 2, 40, 9)), []);
	let empty = player::Event::Samples {
		rate: 44100,
		channels: 2,
		samples: vec![],
	};
	ui.app.update(Event::Player(empty), ui.now);
	ui.draw();
	assert_eq!(ui.rows()[1], idle);

	// After samples it draws the default mode, the bars, in the default
	// style and with the default gradient. The picture is the engine's for
	// that look, cell for cell, and no other mode's.
	play(&mut ui);
	let bars = engine(&ui, &default_look(synesthesia::Mode::Bars), inner);
	assert_eq!(shown(&ui, inner), bars);
	for mode in &synesthesia::Mode::ALL[1..] {
		assert_ne!(engine(&ui, &default_look(*mode), inner), bars, "{mode:?}");
	}
	// The default style is braille, so every glyph is a blank or one of the
	// Unicode Standard's Braille Patterns, and every color is RGB.
	let cells = inked(&ui, inner);
	assert!(!cells.is_empty());
	for (_, _, (glyph, fg, bg)) in &cells {
		let glyph = glyph.chars().next().unwrap();
		assert!(('\u{2800}'..='\u{28ff}').contains(&glyph), "{glyph:?}");
		assert!(matches!(fg, Color::Rgb(..)), "{fg:?}");
		assert_eq!(*bg, Color::Reset);
	}

	// With `[art] colors = "256"`, every color it writes is an entry from 16
	// to 255 of the 256, in every style.
	ui.app.settings.art.colors = Depth::Indexed;
	for style in art::Style::ALL {
		ui.app.settings.synesthesia.style = style;
		ui.draw();
		let cells = inked(&ui, inner);
		let colors: Vec<Color> = cells
			.iter()
			.flat_map(|(_, _, (_, fg, bg))| [*fg, *bg])
			.filter(|color| *color != Color::Reset)
			.collect();
		assert!(!colors.is_empty(), "{style:?}");
		for color in colors {
			assert!(
				matches!(color, Color::Indexed(16..=255)),
				"{style:?}: {color:?}"
			);
		}
	}

	// Once no pane shows Synesthesia the sound is over for it. Samples that
	// were still on their way are dropped, and a pane that comes back names
	// its screen until new ones come.
	ui.leader('n');
	play(&mut ui);
	ui.leader('p');
	assert_eq!(ui.rows()[1], idle);
	assert_eq!(inked(&ui, Rect::new(1, 2, 40, 9)), []);
}

#[test]
fn idle_after_stop() {
	// One pane on the Synesthesia screen, 40 columns by 10 rows inside its
	// border, that has drawn a sound.
	let mut ui = Ui::new(42, 12, quiet());
	for _ in 0..3 {
		ui.leader('n');
	}
	let inner = Rect::new(1, 1, 40, 10);
	let idle = format!("│{:40}│", "synesthesia");
	let hear = |ui: &mut Ui, event| {
		ui.app.update(Event::Player(event), ui.now);
		ui.draw();
	};
	play(&mut ui);
	assert_ne!(ui.rows()[1], idle);
	assert!(!inked(&ui, inner).is_empty());

	// A stop and the end of the queue send the same three events. The last
	// one says the sound is over, and the pane names its screen again and
	// draws nothing else.
	hear(&mut ui, player::Event::State(State::Stopped));
	hear(&mut ui, player::Event::Position(Duration::ZERO));
	assert_ne!(ui.rows()[1], idle);
	hear(&mut ui, player::Event::Quiet);
	assert_eq!(ui.rows()[1], idle);
	assert_eq!(inked(&ui, Rect::new(1, 2, 40, 9)), []);

	// It stays so through every event that holds no frames.
	let empty = player::Event::Samples {
		rate: 44100,
		channels: 2,
		samples: vec![],
	};
	for event in [empty, player::Event::Volume(0.5), player::Event::Quiet] {
		hear(&mut ui, event);
		assert_eq!(ui.rows()[1], idle);
		assert_eq!(inked(&ui, Rect::new(1, 2, 40, 9)), []);
	}

	// The next track's samples bring the picture back.
	play(&mut ui);
	let bars = engine(&ui, &default_look(synesthesia::Mode::Bars), inner);
	assert_eq!(shown(&ui, inner), bars);
	assert!(!inked(&ui, inner).is_empty());
}

#[test]
fn idle_after_pause() {
	let mut ui = Ui::new(42, 12, quiet());
	for _ in 0..3 {
		ui.leader('n');
	}
	let inner = Rect::new(1, 1, 40, 10);
	let idle = format!("│{:40}│", "synesthesia");
	let hear = |ui: &mut Ui, event| {
		ui.app.update(Event::Player(event), ui.now);
		ui.draw();
	};
	// A sample event of a sixtieth of a second, with these frames.
	let samples = |frames: &[f32]| player::Event::Samples {
		rate: 44100,
		channels: 2,
		samples: frames.to_vec(),
	};
	play(&mut ui);
	let playing = shown(&ui, inner);
	assert!(!inked(&ui, inner).is_empty());

	// While a track plays, an event that holds no samples is a late burst
	// and not the end of the sound. The picture stays as it is.
	hear(&mut ui, samples(&[]));
	assert_eq!(shown(&ui, inner), playing);

	// A paused track sends a second of silence. The pane draws the sound
	// all the while, as its bars fall, and never its idle text.
	hear(&mut ui, player::Event::State(State::Paused));
	for event in 0..60 {
		hear(&mut ui, samples(&[0.0; 1470]));
		assert_ne!(ui.rows()[1], idle, "event {event}");
		assert!(
			event >= 10 || !inked(&ui, inner).is_empty(),
			"event {event}"
		);
	}

	// The event that ends the silence says the sound is over, and the pane
	// names its screen again.
	hear(&mut ui, player::Event::Quiet);
	assert_eq!(ui.rows()[1], idle);
	assert_eq!(inked(&ui, Rect::new(1, 2, 40, 9)), []);

	// The first sample event of the sound that resumes ends the idle text,
	// and the picture is the engine's again.
	hear(&mut ui, player::Event::State(State::Playing));
	assert_eq!(ui.rows()[1], idle);
	hear(&mut ui, samples(&[0.25; 1470]));
	assert_ne!(ui.rows()[1], idle);
	play(&mut ui);
	let bars = engine(&ui, &default_look(synesthesia::Mode::Bars), inner);
	assert_eq!(shown(&ui, inner), bars);
	assert!(!inked(&ui, inner).is_empty());
}

#[test]
fn silence_stays() {
	let mut ui = Ui::new(42, 12, quiet());
	for _ in 0..3 {
		ui.leader('n');
	}
	let inner = Rect::new(1, 1, 40, 10);
	let idle = format!("│{:40}│", "synesthesia");
	let hear = |ui: &mut Ui, event| {
		ui.app.update(Event::Player(event), ui.now);
		ui.draw();
	};
	// A second of a playing track's sound, at 60 sample events a second.
	hear(&mut ui, player::Event::State(State::Playing));
	for _ in 0..3 {
		play(&mut ui);
	}
	assert!(!inked(&ui, inner).is_empty());

	// A playing track that falls silent sends a second of zeros and then no
	// sample event, and it never says the sound is over. The pane draws the
	// sound all the while and never its idle text.
	let silence = || player::Event::Samples {
		rate: 44100,
		channels: 2,
		samples: vec![0.0; 1470],
	};
	for event in 0..60 {
		hear(&mut ui, silence());
		assert_ne!(ui.rows()[1], idle, "event {event}");
	}

	// By the end of that second every bar has fallen, so the bars and the
	// mirror draw no cell. That frame stays until the sound comes back, and
	// the pane still doesn't name its screen.
	for mode in [synesthesia::Mode::Bars, synesthesia::Mode::Mirror] {
		ui.app.settings.synesthesia.mode = mode;
		ui.draw();
		assert_eq!(inked(&ui, inner), [], "{mode:?}");
		assert_ne!(ui.rows()[1], idle, "{mode:?}");
	}
	assert_eq!(ui.app.shared.state, State::Playing);
}

#[test]
fn synesthesia_keys() {
	let settings = Settings {
		border: bordered(),
		animation: Animation {
			enabled: false,
			..Animation::default()
		},
		..Settings::default()
	};
	// Two panes side by side on the Synesthesia screen, each 21 columns by 6
	// rows inside its border, with the same sound behind both. The right
	// one has the focus.
	let mut ui = Ui::new(45, 8, settings);
	for _ in 0..3 {
		ui.leader('n');
	}
	ui.leader('v');
	play(&mut ui);
	let (left, right) = (Rect::new(1, 1, 21, 6), Rect::new(23, 1, 21, 6));
	// The alert holds the name and nothing else, as it does for album art.
	let alert = |ui: &Ui, name: &str| {
		let rows = ui.rows();
		let top = format!("┌{}┤", "─".repeat(name.len() + 2));
		assert!(rows[5].ends_with(&top), "{name}: {}", rows[5]);
		assert!(
			rows[6].ends_with(&format!("│ {name} │")),
			"{name}: {}",
			rows[6]
		);
	};
	// A key shows `name` in the alert. Once the alert ends, the right pane
	// draws the engine's picture for `look`, which is another picture than
	// the one before the key, and the left pane draws the default look
	// still.
	let start = default_look(synesthesia::Mode::Bars);
	let mut before = engine(&ui, &start, right);
	assert_eq!(shown(&ui, right), before);
	let mut lands = |ui: &mut Ui, name: &str, look: Look| {
		alert(ui, name);
		ui.wait(1000);
		let picture = engine(ui, &look, right);
		assert_eq!(shown(ui, right), picture, "{name}");
		assert_ne!(picture, before, "{name}");
		assert_eq!(shown(ui, left), engine(ui, &start, left), "{name}");
		before = picture;
	};
	let (plain, shift) = (KeyModifiers::NONE, KeyModifiers::SHIFT);
	let styled = |name: &str| {
		let at = art::Style::ALL.iter().position(|s| s.name() == name);
		Look {
			style: art::Style::ALL[at.unwrap()],
			..start
		}
	};

	// `m` and Down step the style forward from braille, and wrap from ascii
	// to half. `M` and Up step it back, and wrap from half to ascii. Some
	// systems report the capital with shift held and some without.
	for (key, mods, name) in [
		(KeyCode::Char('m'), plain, "ascii"),
		(KeyCode::Char('m'), plain, "half"),
		(KeyCode::Down, plain, "quadrant"),
		(KeyCode::Char('M'), plain, "half"),
		(KeyCode::Char('M'), shift, "ascii"),
		(KeyCode::Up, plain, "braille"),
	] {
		ui.press(key, mods);
		lands(&mut ui, name, styled(name));
	}

	// `v` and Right step the mode forward through all seven and wrap to the
	// first. `V` and Left step it back, and wrap to the last.
	let moded = |name: &str| {
		let modes = synesthesia::Mode::ALL;
		let at = modes.iter().position(|m| m.name() == name);
		default_look(modes[at.unwrap()])
	};
	for (key, mods, name) in [
		(KeyCode::Char('v'), plain, "mirror"),
		(KeyCode::Right, plain, "scope"),
		(KeyCode::Char('v'), plain, "radial"),
		(KeyCode::Char('v'), plain, "led"),
		(KeyCode::Char('v'), plain, "goniometer"),
		(KeyCode::Char('v'), plain, "lorenz"),
		(KeyCode::Right, plain, "bars"),
		(KeyCode::Char('V'), plain, "lorenz"),
		(KeyCode::Char('V'), shift, "goniometer"),
		(KeyCode::Left, plain, "led"),
		(KeyCode::Right, plain, "goniometer"),
	] {
		ui.press(key, mods);
		lands(&mut ui, name, moded(name));
	}

	// `o` turns the goniometer flat, and again turns it back upright.
	for (name, orientation) in [
		("horizontal", Orientation::Horizontal),
		("vertical", Orientation::Vertical),
		("horizontal", Orientation::Horizontal),
	] {
		ui.key('o');
		let look = Look {
			orientation,
			..moded("goniometer")
		};
		lands(&mut ui, name, look);
	}

	// The pane's album art has a style of its own, which the `m` keys above
	// left alone. The pane shows album art in `[art] style`, and a step of
	// that style leaves Synesthesia's alone.
	ui.app.shared.track = Some(Track {
		path: "a.mp3".into(),
		title: "jane doe".into(),
		..Track::default()
	});
	ui.app.shared.cover = Cover::Found(Arc::new(stripes()));
	ui.leader('n');
	let [(_, half), (_, quadrant), ..] = striped();
	let cover = |ui: &Ui| inked(ui, right).into_iter().map(|(_, _, cell)| cell);
	assert_eq!(cover(&ui).collect::<Vec<_>>(), vec![half; 72]);
	ui.key('m');
	alert(&ui, "quadrant");
	ui.wait(1000);
	assert_eq!(cover(&ui).collect::<Vec<_>>(), vec![quadrant; 72]);
	ui.leader('p');
	assert_eq!(shown(&ui, right), before);
}

#[test]
fn synesthesia_config() {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join("synesthesia_config");
	fs::create_dir_all(&dir).unwrap();
	let read = |text: &str| {
		let file = dir.join("settings.toml");
		fs::write(&file, text).unwrap();
		config::read(&file, true).map(|settings| settings.synesthesia)
	};
	// The gradient is the five stops of sawari-vis's tokyo-night theme.
	let defaults = config::Synesthesia {
		mode: synesthesia::Mode::Bars,
		style: art::Style::Braille,
		goniometer: Orientation::Vertical,
		gradient: vec![
			[0x3d, 0x59, 0xa1],
			[0x7a, 0xa2, 0xf7],
			[0x7d, 0xcf, 0xff],
			[0xbb, 0x9a, 0xf7],
			[0xf7, 0x76, 0x8e],
		],
	};

	// A file with no `[synesthesia]` table takes the four defaults, and so
	// does an empty table.
	assert_eq!(read("[pane]\npadding = 1\n").unwrap(), defaults);
	assert_eq!(read("[synesthesia]\n").unwrap(), defaults);

	// Each of the four keys lands in its own field. A hex digit counts in
	// either letter case.
	let set = concat!(
		"[synesthesia]\nmode = \"lorenz\"\nstyle = \"ascii\"\n",
		"goniometer = \"horizontal\"\n",
		"gradient = [\"#000000\", \"#FF8000\", \"#fffffe\"]\n",
	);
	assert_eq!(
		read(set).unwrap(),
		config::Synesthesia {
			mode: synesthesia::Mode::Lorenz,
			style: art::Style::Ascii,
			goniometer: Orientation::Horizontal,
			gradient: vec![[0, 0, 0], [255, 128, 0], [255, 255, 254]],
		}
	);

	// Every mode and both orientations load under the name the alert shows.
	let modes = [
		"bars",
		"mirror",
		"scope",
		"radial",
		"led",
		"goniometer",
		"lorenz",
	];
	assert_eq!(synesthesia::Mode::ALL.map(synesthesia::Mode::name), modes);
	for mode in synesthesia::Mode::ALL {
		let text = format!("[synesthesia]\nmode = \"{}\"\n", mode.name());
		assert_eq!(read(&text).unwrap().mode, mode);
	}
	for (name, way) in [
		("vertical", Orientation::Vertical),
		("horizontal", Orientation::Horizontal),
	] {
		assert_eq!(way.name(), name);
		let text = format!("[synesthesia]\ngoniometer = \"{name}\"\n");
		assert_eq!(read(&text).unwrap().goniometer, way);
	}

	// An unknown mode, style, or orientation, a gradient of fewer than two
	// colors, a color in any form but `#rrggbb`, and an unknown key are each
	// an error. Each fault sits on line 2.
	for text in [
		"[synesthesia]\nmode = \"waterfall\"\n",
		"[synesthesia]\nmode = \"Bars\"\n",
		"[synesthesia]\nstyle = \"eighths\"\n",
		"[synesthesia]\ngoniometer = \"flat\"\n",
		"[synesthesia]\ngradient = []\n",
		"[synesthesia]\ngradient = [\"#3d59a1\"]\n",
		"[synesthesia]\ngradient = \"#3d59a1\"\n",
		"[synesthesia]\ngradient = [\"red\", \"blue\"]\n",
		"[synesthesia]\ngradient = [\"#fff\", \"#000\"]\n",
		"[synesthesia]\ngradient = [\"3d59a1\", \"7aa2f7\"]\n",
		"[synesthesia]\ngradient = [\"#3d59a1ff\", \"#7aa2f7ff\"]\n",
		"[synesthesia]\ngradient = [\"#3d59a1\", \"#+aa2f7\"]\n",
		"[synesthesia]\ngradient = [\"#3d59a1\", \"#7aa2g7\"]\n",
		"[synesthesia]\ngradient = [\"#3d59a1\", 8037111]\n",
		"[synesthesia]\nfps = 60\n",
	] {
		let err = read(text).unwrap_err().to_string();
		assert!(err.contains("line 2"), "line 2 is missing from: {err}");
	}

	// A new Synesthesia pane starts in the mode, the style, and the
	// orientation the table names, and draws with its gradient. The picture
	// is the engine's for that look, on the cell `[art] cell_aspect` gives.
	// Each of the five keys shapes it, so the look with any one of them at
	// its default is another picture.
	let file = dir.join("pane.toml");
	let set = concat!(
		"[art]\ncell_aspect = 1.0\n[synesthesia]\nmode = \"goniometer\"\n",
		"style = \"ascii\"\ngoniometer = \"horizontal\"\n",
		"gradient = [\"#600000\", \"#ffdc00\"]\n",
	);
	fs::write(&file, set).unwrap();
	let mut ui = Ui::new(42, 12, config::read(&file, true).unwrap());
	for _ in 0..3 {
		ui.leader('n');
	}
	play(&mut ui);
	let inner = Rect::new(1, 1, 40, 10);
	let named = Look {
		mode: synesthesia::Mode::Goniometer,
		style: art::Style::Ascii,
		orientation: Orientation::Horizontal,
		gradient: &[[0x60, 0, 0], [0xff, 0xdc, 0]],
		depth: Depth::Truecolor,
		aspect: 1.0,
	};
	let picture = engine(&ui, &named, inner);
	assert_eq!(shown(&ui, inner), picture);
	for other in [
		Look {
			mode: defaults.mode,
			..named
		},
		Look {
			style: defaults.style,
			..named
		},
		Look {
			orientation: defaults.goniometer,
			..named
		},
		Look {
			gradient: &defaults.gradient,
			..named
		},
		Look {
			aspect: 0.5,
			..named
		},
	] {
		assert_ne!(engine(&ui, &other, inner), picture, "{other:?}");
	}
}

#[test]
fn sample_backlog() {
	// Two apps with one pane each on the Synesthesia screen. The first takes
	// its events as the loop does, and the second takes each one alone.
	let mut ui = Ui::new(42, 12, quiet());
	let mut alone = Ui::new(42, 12, quiet());
	for _ in 0..3 {
		ui.leader('n');
		alone.leader('n');
	}
	// The player's sample event for the `frame`th sixtieth of a second of a
	// 110 Hz tone.
	let samples = |frame: usize| {
		let wave = |t: usize| (std::f64::consts::TAU * 110.0 * t as f64 / 44100.0).sin();
		let frames = (frame * 735..(frame + 1) * 735).flat_map(|t| [wave(t) as f32; 2]);
		Event::Player(player::Event::Samples {
			rate: 44100,
			channels: 2,
			samples: frames.collect(),
		})
	};

	// A frame that takes longer than a sixtieth of a second leaves sample
	// events waiting. Here a second and a half of them wait, then the quit
	// key, then a few more.
	let (tx, rx) = mpsc::channel();
	for frame in 1..90 {
		tx.send(samples(frame)).unwrap();
	}
	let quit = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
	tx.send(Event::Key(quit)).unwrap();
	for frame in 90..100 {
		tx.send(samples(frame)).unwrap();
	}

	// One turn of the loop takes every sample event that waits, and the key
	// behind them, before the next frame. So the key waits for one frame
	// and not for 90, and the analyzer has heard each event in its order.
	ui.app.turn(samples(0), &rx).unwrap();
	assert!(ui.app.quit(), "the key still waits behind the samples");
	for frame in 0..90 {
		alone.app.update(samples(frame), alone.now);
	}
	let heard = |ui: &Ui| ui.app.shared.synesthesia.sound().clone();
	assert_eq!(heard(&ui), heard(&alone));

	// The key quits, so the turn ended at it. The next turn takes the rest.
	ui.app.turn(rx.recv().unwrap(), &rx).unwrap();
	assert!(rx.try_recv().is_err());
	for frame in 90..100 {
		alone.app.update(samples(frame), alone.now);
	}
	assert_eq!(heard(&ui), heard(&alone));
}

/// A browser pane on a playlist of twelve tracks, with five of them shown.
/// A step down moves the cursor and not the window until the fourth row,
/// as `browser_scroll` has it for a scrolloff of 1.
fn long_list(test: &str) -> Ui {
	let names: Vec<String> = (1..=12).map(|n| format!("{n:02}.mp3")).collect();
	let tracks: Vec<&str> = names.iter().map(String::as_str).collect();
	let (_, lists) = folders(test, &[("long", &tracks)]);
	let (mut ui, _) = browsing(
		31,
		9,
		Settings {
			library: config::Library {
				path: None,
				playlists: Some(lists),
				defaulted: false,
			},
			list: config::List { scrolloff: 1 },
			..quiet()
		},
	);
	ui.code(KeyCode::Enter);
	ui
}

/// The first track a list shows, and the row the cursor is on.
fn place(ui: &Ui) -> (String, Option<u16>) {
	let first = ui.rows()[3].chars().skip(3).take(2).collect();
	(first, (3..8).find(|y| ui.fg(1, *y) == Color::Cyan))
}

/// A press of a key with no modifier, as the input thread sends it.
fn pressed(code: KeyCode) -> Event {
	Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// One turn of the loop with `waiting` in the channel, where a frame that
/// took long leaves them, and then the next frame. The answer is how many
/// events the turn left waiting.
fn turn(ui: &mut Ui, waiting: impl IntoIterator<Item = Event>) -> usize {
	let (tx, rx) = mpsc::channel();
	for event in waiting {
		tx.send(event).unwrap();
	}
	ui.app.turn(rx.recv().unwrap(), &rx).unwrap();
	ui.draw();
	rx.try_iter().count()
}

#[test]
fn held_merge() {
	let mut ui = long_list("held_merge");
	let j = KeyCode::Char('j');
	assert_eq!(place(&ui), ("01".into(), Some(3)));

	// A held `j` left five presses waiting behind one frame. They are one
	// step down, and none of them waits for the next frame.
	let left = turn(&mut ui, vec![pressed(j); 5]);
	assert_eq!((place(&ui), left), (("01".into(), Some(4)), 0));
	// The key is still down, so its next press steps again.
	turn(&mut ui, [pressed(j)]);
	assert_eq!(place(&ui), ("01".into(), Some(5)));
}

#[test]
fn held_scrub() {
	let mut ui = Ui::new(25, 5, quiet());
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![]);
	let sent = || sent.try_iter().collect::<Vec<_>>();
	assert_eq!(sent(), [Command::Load(vec![])]);

	// Forward and Rewind move the playhead, so every waiting press of a
	// held one acts.
	for (code, command) in [
		(KeyCode::Right, Command::Forward),
		(KeyCode::Left, Command::Rewind),
	] {
		let left = turn(&mut ui, vec![pressed(code); 5]);
		assert_eq!((sent(), left), (vec![command; 5], 0), "{code:?}");
	}
	// Any other key of the same screen is one step.
	let left = turn(&mut ui, vec![pressed(KeyCode::Char('+')); 5]);
	assert_eq!((sent(), left), (vec![Command::VolumeUp], 0));
}

#[test]
fn held_text() {
	let mut ui = long_list("held_text");
	ui.key('/');

	// `a` is a browser key, and the open find takes it as text. Two `a` in
	// a word look the same as a held `a`, so every waiting one is typed.
	let left = turn(&mut ui, vec![pressed(KeyCode::Char('a')); 5]);
	assert_eq!(ui.rows()[1], format!("│{:29}│", "find: aaaaa  0 of 12"));
	assert_eq!(left, 0);

	ui.code(KeyCode::Esc);
	ui.key('/');
	for c in "abcde".chars() {
		ui.key(c);
	}
	assert_eq!(ui.rows()[1], format!("│{:29}│", "find: abcde  0 of 12"));
	// Backspace types no character, so a held one is one step, as any other
	// held key is. Had each press acted, the find would be empty.
	let left = turn(&mut ui, vec![pressed(KeyCode::Backspace); 5]);
	assert_eq!(ui.rows()[1], format!("│{:29}│", "find: abcd  0 of 12"));
	assert_eq!(left, 0);
}

#[test]
fn held_stop() {
	let mut ui = long_list("held_stop");
	let key = |c| pressed(KeyCode::Char(c));
	ui.key('j');
	assert_eq!(place(&ui), ("01".into(), Some(4)));

	// The three `j` are one step down. `k` is another key, so it acts in the
	// same turn and takes the cursor back up. Had each `j` acted, the cursor
	// would be two rows lower, and had `k` gone with them, one row lower.
	let left = turn(&mut ui, ['j', 'j', 'j', 'k'].map(key));
	assert_eq!((place(&ui), left), (("01".into(), Some(4)), 0));

	// The first `/` opens the find. That makes the `/` behind it text, and
	// text is never dropped.
	let left = turn(&mut ui, ['/', '/'].map(key));
	assert_eq!(ui.rows()[1], format!("│{:29}│", "find: /  0 of 12"));
	assert_eq!(left, 0);
}

#[test]
fn held_release() {
	let mut ui = long_list("held_release");
	let j = KeyCode::Char('j');

	// Windows sends a release when a key comes up, and none while the key
	// is held. So a release between two presses of one key means two taps.
	// The release never acts, and each of the three taps does.
	let kind = crossterm::event::KeyEventKind::Release;
	let up = Event::Key(KeyEvent::new_with_kind(j, KeyModifiers::NONE, kind));
	let waiting = [pressed(j), up.clone(), pressed(j), up, pressed(j)];
	let left = turn(&mut ui, waiting);
	assert_eq!((place(&ui), left), (("01".into(), Some(6)), 0));

	// While a Synesthesia pane plays, the player's sample events land
	// between the presses of a held key, and those presses are one step.
	// The cursor is on the fourth row, so that step moves the window.
	let sound = || {
		Event::Player(player::Event::Samples {
			rate: 44100,
			channels: 2,
			samples: vec![0.0; 1470],
		})
	};
	let (a, b, c, d) = (sound(), sound(), sound(), sound());
	let waiting = [pressed(j), a, b, pressed(j), c, d, pressed(j)];
	let left = turn(&mut ui, waiting);
	assert_eq!((place(&ui), left), (("02".into(), Some(6)), 0));
}

/// What a settings file that holds `text` loads as, or the error's text.
fn settings_file(test: &str, text: &str) -> Result<Settings, String> {
	let dir = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
		.unwrap()
		.join(test);
	fs::create_dir_all(&dir).unwrap();
	let file = dir.join("settings.toml");
	fs::write(&file, text).unwrap();
	config::read(&file, true).map_err(|e| e.to_string())
}

/// What a settings file with `spelling` as its leader loads as. The spelling
/// goes in a TOML literal string, which takes a `"` and a `\` as written.
fn led(test: &str, spelling: &str) -> Result<Settings, String> {
	settings_file(test, &format!("[keys]\nleader = '{spelling}'\n"))
}

#[test]
fn leader_key_config() {
	let load = |spelling: &str| led("leader_key_config", spelling);
	let key = |spelling: &str| load(spelling).map(|settings| settings.keys.leader);

	// ctrl-w is the default, with no `[keys]` table and with an empty one.
	// tmux spells ctrl two ways.
	let default = Settings::default();
	assert_eq!(load("C-w"), Ok(default.clone()));
	assert_eq!(load("^w"), Ok(default.clone()));
	let empty = settings_file("leader_key_config", "[keys]\n");
	assert_eq!(empty, Ok(default.clone()));

	// A key stands for itself, a prefix goes before a key or a name, and
	// prefixes combine. tmux(1) §KEY BINDINGS lists the prefixes.
	let spellings = [
		"~", "`", "A", "z", "\"", "\\", "^", "M-a", "M-~", "M--", "C-M-a", "S-Tab", "S-F5",
		"C-S-F1",
	];
	for spelling in spellings {
		let loaded = load(spelling);
		assert!(loaded.is_ok(), "{spelling}: {loaded:?}");
		assert_ne!(loaded, Ok(default.clone()), "{spelling}");
	}
	assert_eq!(key("C-M-a"), key("M-C-a"));
	assert_eq!(key("C-M-a"), key("^M-a"));
	assert_ne!(key("A"), key("z"));
	assert_ne!(key("M-a"), key("C-M-a"));

	// Every special key name the same section lists. Alt goes on each one,
	// because vibez binds most of them bare.
	let names = [
		"Up", "Down", "Left", "Right", "BSpace", "BTab", "DC", "End", "Enter", "Escape", "F1",
		"F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "Home", "IC", "NPage",
		"PageDown", "PgDn", "PPage", "PageUp", "PgUp", "Space", "Tab",
	];
	let keys: Vec<_> = names.iter().map(|name| key(&format!("M-{name}"))).collect();
	// A name that is no key fails as one tmux doesn't spell. An open input
	// takes these five with any modifier held, so each is a key vibez
	// already uses, and that error shows the name is a key.
	let taken = ["Left", "Right", "BSpace", "Enter", "Escape"];
	// The section gives page down three names and page up three, and every
	// other name is a key of its own.
	for (a, name) in names.iter().enumerate() {
		match &keys[a] {
			Ok(_) => assert!(!taken.contains(name), "{name}"),
			Err(e) => assert!(
				taken.contains(name) && e.contains("is already a key in"),
				"{name}: {e}"
			),
		}
		for (b, other) in names.iter().enumerate() {
			let (Ok(key), Ok(twin)) = (&keys[a], &keys[b]) else {
				continue;
			};
			let page = |n: &&str| ["NPage", "PageDown", "PgDn"].contains(n);
			let up = |n: &&str| ["PPage", "PageUp", "PgUp"].contains(n);
			let same = a == b || page(name) && page(other) || up(name) && up(other);
			assert_eq!(key == twin, same, "{name} {other}");
		}
	}
	// The names vibez binds nowhere load bare too.
	for name in ["BTab", "DC", "IC", "Tab", "F1", "F12"] {
		assert!(load(name).is_ok(), "{name}");
	}

	// None of these spells a key: no key at all, an unknown name, a name in
	// another case, a word the section only glosses a name with, a function
	// key it doesn't list, an unknown prefix, a prefix with no key, shift on
	// a single character, and a second key.
	let wrong = [
		"", "Foo", "tab", "ESCAPE", "Delete", "Insert", "F0", "F13", "F01", "X-a", "C-", "M-S-",
		"S-a", "S-A", "S-~", "C-S-a", "C-w C-w", "C-wx", "ab", "~~", "a b",
	];
	for spelling in wrong {
		let error = load(spelling).unwrap_err();
		let said = format!("{spelling:?} is no key as tmux spells one");
		assert!(error.contains(&said), "{spelling}: {error}");
	}
	// A ctrl key that macOS and Linux report as another key could never be
	// pressed there, so it is no leader, and the error names the key it
	// arrives as. Crossterm 0.29 reports ctrl with a capital as the small
	// letter with ctrl, ctrl with `i` or `m` as Tab or Enter, ctrl with `[`
	// as Esc, ctrl with `@` as space with ctrl, and ctrl with `\`, `]`, `^`,
	// or `_` as `4`, `5`, `6`, or `7` with ctrl. Alt stays on all but Esc.
	for (spelling, sent) in [
		("C-W", "C-w"),
		("^W", "C-w"),
		("C-M-W", "C-M-w"),
		("C-i", "Tab"),
		("C-I", "Tab"),
		("C-@", "C-Space"),
		("C-\\", "C-4"),
		("C-]", "C-5"),
		("^^", "C-6"),
		("C-_", "C-7"),
	] {
		let error = load(spelling).unwrap_err();
		let said = format!(
			"{spelling:?} arrives as {sent:?} on macOS and Linux, so spell the leader that way"
		);
		assert!(error.contains(&said), "{spelling}: {error}");
		assert!(load(sent).is_ok(), "{sent}");
	}
	// The key it arrives as can be one that vibez already uses.
	for (spelling, sent, table) in [
		("C-C", "C-c", "normal mode"),
		("^C", "C-c", "normal mode"),
		("C-m", "Enter", "the track metadata screen"),
		("C-M-m", "M-Enter", "the track metadata screen"),
		("C-[", "Escape", "focus mode"),
		("C-M-[", "Escape", "focus mode"),
		// Alt is an Esc sent first, and two Escs are reported as one.
		("M-Escape", "Escape", "focus mode"),
	] {
		let error = load(spelling).unwrap_err();
		let said = format!(
			"{spelling:?} arrives as {sent:?} on macOS and Linux, and {sent:?} is already a key in {table}"
		);
		assert!(error.contains(&said), "{spelling}: {error}");
	}
	// The Esc that alt sends, with `[` or `O` after it, starts an escape
	// sequence there, so the key never arrives. A small `o` starts none.
	for spelling in ["M-[", "M-O"] {
		let error = load(spelling).unwrap_err();
		let said = format!("{spelling:?} arrives as no key on macOS and Linux");
		assert!(error.contains(&said), "{spelling}: {error}");
	}
	assert!(load("M-o").is_ok());
	// A control character is no key either, and the value is a string.
	for value in ["\"\\t\"", "\"\\u001b\"", "5", "[\"~\"]"] {
		let text = format!("[keys]\nleader = {value}\n");
		assert!(
			settings_file("leader_key_config", &text).is_err(),
			"{value}"
		);
	}
	// The leader is the only key a setting picks.
	let other = settings_file("leader_key_config", "[keys]\nquit = \"q\"\n");
	assert!(other.unwrap_err().contains("unknown field `quit`"));
}

#[test]
fn leader_key_clash() {
	let load = |spelling: &str| led("leader_key_clash", spelling);

	// A key that a table already binds is no leader. The error names the key
	// and the first table that binds it: a mode's, the leader's, or a
	// screen's.
	for (spelling, table) in [
		("j", "focus mode"),
		("q", "the leader's table"),
		("Escape", "focus mode"),
		("Left", "focus mode"),
		("C-c", "normal mode"),
		("^c", "normal mode"),
		("Space", "the now-playing screen"),
		(" ", "the now-playing screen"),
		("u", "the track metadata screen"),
		("/", "the playlist browser"),
		("o", "the Synesthesia screen"),
		// A screen takes these with no row in a table. An open input takes
		// Backspace, Left, Right, Enter, and Esc with any modifier held. The
		// browser's Delete question takes `y`, with ctrl and alt too,
		// because Windows reports AltGr as the two together.
		("BSpace", "the track metadata screen"),
		("M-BSpace", "the track metadata screen"),
		("C-BSpace", "the track metadata screen"),
		("M-Left", "the track metadata screen"),
		("S-Right", "the track metadata screen"),
		("M-Enter", "the track metadata screen"),
		("C-S-Escape", "the track metadata screen"),
		("y", "the playlist browser"),
		("C-M-y", "the playlist browser"),
	] {
		let error = load(spelling).unwrap_err();
		let said = format!("{spelling:?} is already a key in {table}");
		assert!(error.contains(&said), "{spelling}: {error}");
		// The error is the file's, so it says where the key is.
		assert!(error.contains("settings.toml") && error.contains("line 2"));
	}
	// A key matches with shift reported and without, so either row clashes.
	// The browser binds `G` both ways, and Shift+Up without a bare twin.
	for (spelling, table) in [
		("G", "the playlist browser"),
		("S-Up", "the playlist browser"),
		("M", "the Synesthesia screen"),
		("+", "the now-playing screen"),
	] {
		let error = load(spelling).unwrap_err();
		let said = format!("{spelling:?} is already a key in {table}");
		assert!(error.contains(&said), "{spelling}: {error}");
	}

	// A key no table binds loads, and so does a bound key with a prefix no
	// row has.
	for spelling in ["~", "`", "M-j", "C-q", "M-Up", "C-Home"] {
		let loaded = load(spelling);
		assert!(loaded.is_ok(), "{spelling}: {loaded:?}");
	}
}

/// A quiet UI whose leader is `spelling`.
fn led_ui(width: u16, height: u16, spelling: &str) -> Ui {
	let leader = spelling.parse().unwrap();
	let keys = config::Keys { leader };
	Ui::new(width, height, Settings { keys, ..quiet() })
}

/// Whether a press of this key and then `n` steps a new pane to its next
/// screen, which is what the leader and `n` do.
fn leads(spelling: &str, code: KeyCode, modifiers: KeyModifiers) -> bool {
	let mut ui = led_ui(31, 7, spelling);
	assert_eq!(screens(&ui), ["now playing"]);
	ui.press(code, modifiers);
	ui.key('n');
	let stepped = screens(&ui) == ["track metadata"];
	assert!(stepped || screens(&ui) == ["now playing"]);
	stepped
}

#[test]
fn leader_key_custom() {
	use KeyCode::{Char, Delete, End, Esc, F, Home, Insert, PageDown, PageUp, Tab};
	let (plain, ctrl, alt) = (KeyModifiers::NONE, KeyModifiers::CONTROL, KeyModifiers::ALT);

	// With `~` as the leader, `~` and then a leader key acts, in normal mode
	// and inside a mode.
	let mut ui = led_ui(31, 7, "~");
	ui.key('~');
	ui.key('n');
	assert_eq!(screens(&ui), ["track metadata"]);
	ui.key('~');
	ui.key('f');
	assert_eq!(ui.app.shell.mode(), Mode::Focus);
	ui.key('~');
	ui.key('r');
	assert_eq!(ui.app.shell.mode(), Mode::Resize);
	ui.key('~');
	ui.key('p');
	assert_eq!(screens(&ui), ["now playing"]);
	ui.code(Esc);

	// ctrl-w is the leader no more, so `n` after it is the screen's own key.
	ui.press(Char('w'), ctrl);
	ui.key('n');
	assert_eq!(screens(&ui), ["now playing"]);
	assert!(!leads("~", Char('w'), ctrl));
	assert!(!leads("`", Char('w'), ctrl));
	// It still is when the setting names it.
	assert!(leads("C-w", Char('w'), ctrl));

	// Each spelling is the key crossterm reports for it. The names are those
	// of tmux(1) §KEY BINDINGS, where DC is Delete, IC is Insert, and page
	// down and page up have three names each.
	for (spelling, code, mods) in [
		("`", Char('`'), plain),
		("^w", Char('w'), ctrl),
		("M-a", Char('a'), alt),
		("C-M-a", Char('a'), ctrl | alt),
		("M-C-a", Char('a'), ctrl | alt),
		("C-6", Char('6'), ctrl),
		("DC", Delete, plain),
		("IC", Insert, plain),
		("Tab", Tab, plain),
		("F1", F(1), plain),
		("F12", F(12), plain),
		("C-F5", F(5), ctrl),
		("S-F5", F(5), KeyModifiers::SHIFT),
		("M-Up", KeyCode::Up, alt),
		("M-Down", KeyCode::Down, alt),
		("M-End", End, alt),
		("M-Home", Home, alt),
		("M-NPage", PageDown, alt),
		("M-PageDown", PageDown, alt),
		("M-PgDn", PageDown, alt),
		("M-PPage", PageUp, alt),
		("M-PageUp", PageUp, alt),
		("M-PgUp", PageUp, alt),
		("M-Space", Char(' '), alt),
	] {
		assert!(leads(spelling, code, mods), "{spelling}");
	}

	// A leader is its key with its own modifiers and no others.
	assert!(!leads("M-a", Char('a'), plain));
	assert!(!leads("M-a", Char('a'), ctrl | alt));
	assert!(!leads("S-F5", F(5), plain));
	assert!(!leads("F1", F(2), plain));
}

#[test]
fn leader_key_shift() {
	use KeyCode::{BackTab, Char, Tab};
	let (plain, shift, alt) = (KeyModifiers::NONE, KeyModifiers::SHIFT, KeyModifiers::ALT);

	// A shifted symbol arrives with shift held on Windows and bare on other
	// systems. A capital arrives with shift held on every system, and bare
	// under caps lock on Windows. The leader is the key either way.
	for (spelling, c) in [("~", '~'), ("A", 'A')] {
		assert!(leads(spelling, Char(c), plain), "{spelling}");
		assert!(leads(spelling, Char(c), shift), "{spelling}");
	}
	// A prefix stays on both.
	assert!(leads("M-A", Char('A'), alt));
	assert!(leads("M-A", Char('A'), alt | shift));
	assert!(!leads("M-A", Char('A'), shift));
	// A capital is not its small letter.
	assert!(!leads("A", Char('a'), plain));

	// Crossterm reports back-tab with shift held, on every system. tmux
	// spells that key by its name and as shift on Tab.
	for spelling in ["BTab", "S-Tab"] {
		assert!(leads(spelling, BackTab, shift), "{spelling}");
		assert!(leads(spelling, BackTab, plain), "{spelling}");
		assert!(!leads(spelling, Tab, plain), "{spelling}");
	}
	assert!(!leads("Tab", BackTab, shift));
}

#[test]
fn leader_key_twice() {
	let (_, lists) = folders("leader_key_twice", &[("mix", &["a.mp3"])]);
	let settings = |spelling: &str| Settings {
		library: config::Library {
			path: None,
			playlists: Some(lists.clone()),
			defaulted: false,
		},
		keys: config::Keys {
			leader: spelling.parse().unwrap(),
		},
		..quiet()
	};
	let row = |text: &str| format!("│{text:29}│");
	let twice = |ui: &mut Ui| {
		ui.key('~');
		ui.key('~');
	};

	// `~` is the leader, and two steps of the screen reach the browser.
	let mut ui = Ui::new(31, 9, settings("~"));
	ui.app.scan(None, None, ui.now);
	for _ in 0..2 {
		ui.key('~');
		ui.key('n');
	}
	assert_eq!(ui.rows()[1], row("playlists · 1"));

	// With no input open, the leader twice does nothing. It ends the leader
	// too, so the `n` after it is the browser's key and not the leader's.
	let top = ui.buffer();
	twice(&mut ui);
	assert_eq!(ui.buffer(), top);
	ui.key('n');
	assert_eq!(ui.rows()[1], row("name: ▏"));

	// In a name, each pair types one `~`. Windows reports `~` with shift
	// held, and that pair types one too.
	ui.key('a');
	twice(&mut ui);
	ui.key('b');
	assert_eq!(ui.rows()[1], row("name: a~b▏"));
	ui.press(KeyCode::Char('~'), KeyModifiers::SHIFT);
	ui.press(KeyCode::Char('~'), KeyModifiers::SHIFT);
	assert_eq!(ui.rows()[1], row("name: a~b~▏"));
	ui.code(KeyCode::Esc);
	assert_eq!(ui.buffer(), top);

	// In a find too. One `~` alone is still the leader there, and Esc
	// cancels it and leaves the find open.
	ui.key('/');
	twice(&mut ui);
	assert_eq!(ui.rows()[1], row("find: ~  0 of 1"));
	ui.key('~');
	ui.code(KeyCode::Esc);
	assert_eq!(ui.rows()[1], row("find: ~  0 of 1"));

	// Both presses of a pair waited behind one frame. The second one is not
	// a held key's repeat, so the pair still types its `~`.
	let left = turn(&mut ui, vec![pressed(KeyCode::Char('~')); 2]);
	assert_eq!(ui.rows()[1], row("find: ~~  0 of 1"));
	assert_eq!(left, 0);

	// Only normal mode hands a key to a screen. In focus mode the pair
	// types nothing into the find that is still open.
	ui.key('~');
	ui.key('f');
	assert_eq!(ui.app.shell.mode(), Mode::Focus);
	twice(&mut ui);
	ui.code(KeyCode::Esc);
	assert_eq!(ui.app.shell.mode(), Mode::Normal);
	assert_eq!(ui.rows()[1], row("find: ~~  0 of 1"));
	ui.code(KeyCode::Esc);
	assert_eq!(ui.buffer(), top);

	// The Delete question takes the pair as any key but `y`, so it goes
	// away and the playlist stays.
	ui.key('d');
	assert_eq!(ui.rows()[1], row("delete mix? y/n"));
	twice(&mut ui);
	assert_eq!(ui.buffer(), top);
	assert!(lists.join("mix.m3u8").exists());

	// ctrl-w types no character, so the default leader twice types nothing
	// into a find. The pair ends the leader, so the `n` after it is text.
	let mut ui = Ui::new(31, 9, settings("C-w"));
	ui.app.scan(None, None, ui.now);
	ui.leader('n');
	ui.leader('n');
	ui.key('/');
	ui.key('m');
	assert_eq!(ui.rows()[1], row("find: m  1 of 1"));
	ui.press(KeyCode::Char('w'), KeyModifiers::CONTROL);
	ui.press(KeyCode::Char('w'), KeyModifiers::CONTROL);
	assert_eq!(ui.rows()[1], row("find: m  1 of 1"));
	ui.key('n');
	assert_eq!(ui.rows()[1], row("find: mn  0 of 1"));
}

#[test]
fn leader_dead_ctrl() {
	let load = |spelling: &str| led("leader_dead_ctrl", spelling);

	// `parse_event` in crossterm 0.29's src/event/sys/unix/parse.rs reports
	// ctrl with a character for a small letter from `a` to `z`, a digit from
	// `4` to `7`, and space, and for no other. So ctrl with any other
	// character could never be pressed on macOS and Linux, and it is no
	// leader, with alt or without. The parser can't say what a terminal
	// sends for one, so the error names no key.
	let dead = [
		"C-`", "C-{", "C-~", "C-?", "C-;", "C-1", "C-9", "C-/", "^1", "C-|", "C-}", "C-3", "C-8",
		"C-0", "C-=", "C-é", "C-M-1", "C-M-;",
	];
	// It reports the tab byte as Tab with no ctrl, and back-tab with shift
	// alone. So ctrl on either could never be pressed there, and it is no
	// leader, by its name or as shift on Tab, with alt or without.
	let tabs = [
		"C-Tab",
		"C-M-Tab",
		"C-BTab",
		"C-S-Tab",
		"^Tab",
		"C-M-BTab",
		"C-M-S-Tab",
	];
	for spelling in dead.into_iter().chain(tabs) {
		let error = load(spelling).unwrap_err();
		let said = format!("{spelling:?} arrives as another key or as none on macOS and Linux");
		assert!(error.contains(&said), "{spelling}: {error}");
		// The error is the file's, so it says where the key is.
		assert!(error.contains("settings.toml") && error.contains("line 2"));
	}

	// A ctrl key the parser reports as itself still loads. The terminal is
	// in raw mode, so ctrl with `j` is that key and no line break.
	for spelling in [
		"C-a", "C-j", "C-z", "C-4", "C-7", "C-Space", "C-M-a", "C-M-5",
	] {
		let loaded = load(spelling);
		assert!(loaded.is_ok(), "{spelling}: {loaded:?}");
	}
	// Alt alone is an Esc sent first, so the character after it arrives as
	// itself, and ctrl on a named key arrives as an escape sequence.
	for spelling in ["M-1", "M-;", "C-F5", "C-Home"] {
		let loaded = load(spelling);
		assert!(loaded.is_ok(), "{spelling}: {loaded:?}");
	}
	// Tab and back-tab with no ctrl arrive as themselves.
	for spelling in ["Tab", "M-Tab", "BTab", "S-Tab"] {
		let loaded = load(spelling);
		assert!(loaded.is_ok(), "{spelling}: {loaded:?}");
	}
}

#[test]
fn leader_altgr() {
	use KeyCode::{Char, F};
	let (plain, shift) = (KeyModifiers::NONE, KeyModifiers::SHIFT);
	let (ctrl, alt) = (KeyModifiers::CONTROL, KeyModifiers::ALT);

	// Windows reports a character typed with AltGr as one typed with ctrl
	// and alt both held, and with Shift too when the layout needs it. So a
	// leader that is a character with no ctrl and no alt of its own is the
	// leader in those two reports as well, on every system.
	assert!(leads("@", Char('@'), ctrl | alt));
	assert!(leads("~", Char('~'), ctrl | alt | shift));
	for (spelling, c) in [("@", '@'), ("~", '~'), ("z", 'z'), ("A", 'A')] {
		assert!(leads(spelling, Char(c), plain), "{spelling}");
		assert!(leads(spelling, Char(c), ctrl | alt), "{spelling}");
		assert!(leads(spelling, Char(c), ctrl | alt | shift), "{spelling}");
		// One of the two alone is another key.
		assert!(!leads(spelling, Char(c), ctrl), "{spelling}");
		assert!(!leads(spelling, Char(c), alt), "{spelling}");
	}
	// A leader with ctrl or alt of its own, or one that is no character,
	// gets no such report.
	assert!(!leads("M-@", Char('@'), ctrl | alt));
	assert!(!leads("C-a", Char('a'), ctrl | alt));
	assert!(!leads("F1", F(1), ctrl | alt));

	// Pressed twice in a name, the leader types its character once.
	let (_, lists) = folders("leader_altgr", &[]);
	let settings = Settings {
		library: config::Library {
			path: None,
			playlists: Some(lists),
			defaulted: false,
		},
		keys: config::Keys {
			leader: "@".parse().unwrap(),
		},
		..quiet()
	};
	let mut ui = Ui::new(31, 9, settings);
	ui.app.scan(None, None, ui.now);
	for _ in 0..2 {
		ui.press(Char('@'), ctrl | alt);
		ui.key('n');
	}
	ui.key('n');
	ui.press(Char('@'), ctrl | alt);
	ui.press(Char('@'), ctrl | alt);
	assert_eq!(ui.rows()[1], format!("│{:29}│", "name: @▏"));
}

#[test]
fn caps_ctrl() {
	use KeyCode::Char;
	let (ctrl, shift, alt) = (
		KeyModifiers::CONTROL,
		KeyModifiers::SHIFT,
		KeyModifiers::ALT,
	);

	// Under caps lock, Windows reports ctrl with a letter as the capital
	// with ctrl held and no Shift. A Windows CI machine sent ctrl+`c` as `C`
	// and ctrl+`w` as `W` that way. Each is still its key.
	let mut ui = Ui::new(31, 7, quiet());
	ui.press(Char('C'), ctrl);
	assert!(ui.app.quit());
	assert!(leads("C-w", Char('W'), ctrl));
	assert!(leads("C-q", Char('Q'), ctrl));
	// Alt held with ctrl changes nothing, so a leader with both still
	// starts, and so does a character leader from ctrl and alt.
	assert!(leads("C-M-a", Char('A'), ctrl | alt));
	assert!(leads("é", Char('É'), ctrl | alt));

	// A capital with ctrl and Shift is another key, and it quits nothing.
	let mut ui = Ui::new(31, 7, quiet());
	ui.press(Char('C'), ctrl | shift);
	assert!(!ui.app.quit());
	assert!(!leads("C-w", Char('W'), ctrl | shift));
	assert!(!leads("C-M-a", Char('A'), ctrl | alt | shift));

	// The key as reported comes first. With `A` as the leader, ctrl, alt,
	// and `A` is the leader typed with AltGr, and `a` has no part in it.
	assert!(leads("A", Char('A'), ctrl | alt));
	assert!(!leads("A", Char('a'), ctrl | alt));
}

#[test]
fn held_shift_release() {
	use KeyCode::{Char, Down};
	use crossterm::event::KeyEventKind::{Press, Release};
	let key = |code, mods, kind| Event::Key(KeyEvent::new_with_kind(code, mods, kind));
	let (plain, shift, ctrl) = (
		KeyModifiers::NONE,
		KeyModifiers::SHIFT,
		KeyModifiers::CONTROL,
	);
	let mut ui = long_list("held_shift_release");
	assert_eq!(place(&ui), ("01".into(), Some(3)));

	// A held `J` with no release is one step. The track moves a row down,
	// and the cursor follows it.
	let left = turn(&mut ui, [(); 3].map(|_| key(Char('J'), shift, Press)));
	assert_eq!((place(&ui), left), (("02".into(), Some(4)), 0));

	// Windows makes no event when Shift comes up. When it comes up before
	// its key, the key's release has no Shift, and a capital's release is
	// the small letter. That is still the key's release, so the press after
	// it is a second tap, and each pair here is two steps. The second pair
	// moves the window.
	for (code, released, at) in [(Down, Down, ("02", 6)), (Char('J'), Char('j'), ("04", 6))] {
		let waiting = [
			key(code, shift, Press),
			key(released, plain, Release),
			key(code, shift, Press),
		];
		let left = turn(&mut ui, waiting);
		assert_eq!((place(&ui), left), ((at.0.into(), Some(at.1)), 0));
	}

	// Ctrl let go first leaves a bare release too. The second tap of the
	// leader ends it, so the third starts it again, and `n` steps the
	// screen.
	let mut ui = Ui::new(31, 7, quiet());
	let (w, up) = (key(Char('w'), ctrl, Press), key(Char('w'), plain, Release));
	let n = pressed(Char('n'));
	let waiting = [w.clone(), up.clone(), w.clone(), up, w, n];
	let left = turn(&mut ui, waiting);
	assert_eq!(
		(screens(&ui), left),
		(vec!["track metadata".to_string()], 0)
	);

	// The release of another key ends no merge. `+` comes up as `=` where
	// Shift came up first, and vibez can't know the two are one key, so a
	// second tap of `+` behind the same frame is still dropped.
	let mut ui = Ui::new(25, 5, quiet());
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![]);
	assert_eq!(sent.try_iter().count(), 1);
	let waiting = [
		key(Char('+'), shift, Press),
		key(Char('='), plain, Release),
		key(Char('+'), shift, Press),
	];
	let left = turn(&mut ui, waiting);
	let sent: Vec<_> = sent.try_iter().collect();
	assert_eq!((sent, left), (vec![Command::VolumeUp], 0));
}

#[test]
fn slow_esc_back() {
	// Focus mode over a playlist's page, in two apps. The first takes both
	// presses of Esc in one turn, and the second takes each with its frame.
	let mut ui = long_list("slow_esc_back");
	let mut alone = long_list("slow_esc_back_alone");
	ui.leader('f');
	alone.leader('f');
	assert_eq!(ui.app.shell.mode(), Mode::Focus);

	// The first Esc leaves the mode. That makes the Esc behind it the
	// browser's key, which goes back a page, so it is no repeat of the first
	// and it acts.
	let left = turn(&mut ui, vec![pressed(KeyCode::Esc); 2]);
	assert_eq!((ui.app.shell.mode(), left), (Mode::Normal, 0));
	assert_eq!(ui.rows()[1], format!("│{:29}│", "playlists · 1"));
	alone.code(KeyCode::Esc);
	alone.code(KeyCode::Esc);
	assert_eq!(ui.rows(), alone.rows());
}

#[test]
fn slow_leader_twice() {
	let (_, lists) = folders("slow_leader_twice", &[("mix", &["a.mp3"])]);
	let settings = Settings {
		library: config::Library {
			path: None,
			playlists: Some(lists),
			defaulted: false,
		},
		keys: config::Keys {
			leader: "~".parse().unwrap(),
		},
		..quiet()
	};
	// `~` is the leader, two steps of the screen reach the browser, and `/`
	// opens its find.
	let mut ui = Ui::new(31, 9, settings);
	ui.app.scan(None, None, ui.now);
	for _ in 0..2 {
		ui.key('~');
		ui.key('n');
	}
	ui.key('/');

	// Each pair of the leader types one `~`, however many pairs wait behind
	// one frame. The second press of a pair has no row in the leader's
	// table, so it is no repeat of the first, and the press after it is the
	// leader again and no repeat of the second.
	for (pairs, find) in [(1, "~"), (2, "~~~"), (3, "~~~~~~")] {
		let left = turn(&mut ui, vec![pressed(KeyCode::Char('~')); 2 * pairs]);
		let row = format!("find: {find}  0 of 1");
		assert_eq!((ui.rows()[1].clone(), left), (format!("│{row:29}│"), 0));
	}
}

#[test]
fn slow_leader_step() {
	// Now playing with the default leader, and the far end of the player's
	// handle.
	let mut ui = Ui::new(31, 7, quiet());
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![]);
	assert_eq!(sent.try_iter().count(), 1);

	// macOS and Linux send no release between two taps. The second tap of
	// the leader ends it, and the third starts it again, so `n` steps the
	// screen. Had the third tap gone as a repeat of the second, `n` would
	// be the screen's key for the next track.
	let w = Event::Key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
	let waiting = [w.clone(), w.clone(), w, pressed(KeyCode::Char('n'))];
	let left = turn(&mut ui, waiting);
	assert_eq!(
		(screens(&ui), left),
		(vec!["track metadata".to_string()], 0)
	);
	assert_eq!(sent.try_iter().count(), 0);
}

#[test]
fn slow_same_merges() {
	// The pick page over a playlist's page, so the browser is two pages
	// deep.
	let mut ui = long_list("slow_same_merges");
	ui.key('a');
	assert_eq!(ui.rows()[1], format!("│{:29}│", "‹ add to  Esc"));

	// Each Esc here goes back a page. A press that means what the one before
	// it meant is still a held key's repeat, so the three are one step back,
	// to the playlist's page and not to the top one.
	let left = turn(&mut ui, vec![pressed(KeyCode::Esc); 3]);
	assert_eq!(ui.rows()[1], format!("│{:29}│", "‹ long  Esc"));
	assert_eq!(left, 0);

	// A held `j` left eight presses waiting, and they are one row down.
	assert_eq!(place(&ui), ("01".into(), Some(3)));
	let left = turn(&mut ui, vec![pressed(KeyCode::Char('j')); 8]);
	assert_eq!((place(&ui), left), (("01".into(), Some(4)), 0));
}

/// The loop with `waiting` in the channel, where a frame that took long
/// leaves them: a turn and its frame, again and again until nothing waits.
/// Each turn starts with the press the last one kept, as `run` has it, and
/// with the next waiting event when it kept none. The answer is how many
/// frames that took.
fn slow(ui: &mut Ui, waiting: impl IntoIterator<Item = Event>) -> usize {
	let (tx, rx) = mpsc::channel();
	for event in waiting {
		tx.send(event).unwrap();
	}
	let mut frames = 0;
	while let Some(event) = ui.app.kept().or_else(|| rx.try_recv().ok()) {
		ui.app.turn(event, &rx).unwrap();
		ui.draw();
		frames += 1;
	}
	frames
}

/// The number of the track under each browser cursor in column `x`, from
/// the top pane down.
fn cursors(ui: &Ui, x: u16) -> Vec<String> {
	let rows = ui.rows();
	let text = |y: u16, from: u16, n| -> String {
		let row = rows[usize::from(y)].chars();
		row.skip(from.into()).take(n).collect()
	};
	let on = |y: &u16| text(*y, x, 1) == "┃" && ui.fg(x, *y) == Color::Cyan;
	let ys = (0..rows.len() as u16).filter(on);
	ys.map(|y| text(y, x + 2, 2)).collect()
}

/// `long_list` in a terminal of 13 rows, so the list shows nine tracks.
fn tall_list(test: &str) -> Ui {
	let mut ui = long_list(test);
	ui.resize(31, 13);
	ui
}

/// A press of the default leader.
fn ctrl_w() -> Event {
	Event::Key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL))
}

#[test]
fn slow_split_stop() {
	// Now playing, and the far end of the player's handle.
	let mut ui = Ui::new(40, 20, quiet());
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![]);
	assert_eq!(sent.try_iter().count(), 1);

	// The first `s` is the leader's key and splits the pane. The second is
	// the screen's key and stops the player, so it is no repeat of the
	// first. The split changed the layout, so the second `s` waits for the
	// frame after it and acts then.
	let s = pressed(KeyCode::Char('s'));
	let frames = slow(&mut ui, [ctrl_w(), s.clone(), s]);
	let panes = ui.app.shell.panes.panes().map(|panes| panes.len());
	let sent: Vec<_> = sent.try_iter().collect();
	assert_eq!((panes, sent, frames), (Some(2), vec![Command::Stop], 2));
}

#[test]
fn slow_resize_page() {
	// Two apps on the twelve tracks, with five of them shown. The terminal
	// grows to 13 rows, so the next frame shows nine.
	let mut ui = long_list("slow_resize_page");
	let mut alone = long_list("slow_resize_page_alone");
	assert_eq!(cursors(&ui, 1), ["01"]);

	// The resize and the page key waited behind one frame. The page key
	// waits for the frame that draws the new size, so it steps by the nine
	// rows of that frame and not by the five of the frame before.
	ui.term.backend_mut().resize(31, 13);
	let frames = slow(&mut ui, [Event::Resize, pressed(KeyCode::PageDown)]);
	assert_eq!((cursors(&ui, 1), frames), (vec!["10".to_string()], 2));
	// With a frame between the two it lands on the same row.
	alone.resize(31, 13);
	alone.code(KeyCode::PageDown);
	assert_eq!(ui.buffer(), alone.buffer());
}

#[test]
fn slow_split_page() {
	let mut ui = tall_list("slow_split_page");
	let mut alone = tall_list("slow_split_page_alone");
	let (v, enter) = (pressed(KeyCode::Char('v')), pressed(KeyCode::Enter));

	// The split's new pane is on the right, and no frame has drawn it yet.
	// Enter waits for the frame that does, so the page key behind it steps
	// by the nine rows the pane shows and not by one.
	let frames = slow(&mut ui, [ctrl_w(), v, enter, pressed(KeyCode::PageDown)]);
	assert_eq!((cursors(&ui, 16), frames), (vec!["10".to_string()], 2));
	assert_eq!(cursors(&ui, 1), ["01"]);
	alone.leader('v');
	alone.code(KeyCode::Enter);
	alone.code(KeyCode::PageDown);
	assert_eq!(ui.buffer(), alone.buffer());
}

#[test]
fn slow_resize_fold() {
	let mut ui = long_list("slow_resize_fold");
	ui.term.backend_mut().resize(31, 13);

	// A window's drag left four resizes waiting behind one frame, and then
	// a page key. One turn takes all four and keeps the key, so nothing is
	// left on the channel and the cursor has not moved.
	let (tx, rx) = mpsc::channel();
	for event in [(); 4].map(|_| Event::Resize) {
		tx.send(event).unwrap();
	}
	tx.send(pressed(KeyCode::PageDown)).unwrap();
	ui.app.turn(rx.recv().unwrap(), &rx).unwrap();
	ui.draw();
	assert!(rx.try_recv().is_err());
	assert_eq!(cursors(&ui, 1), ["01"]);

	// The kept key starts the next turn, after that one frame, and steps by
	// the nine rows the frame drew.
	let kept = ui.app.kept().expect("the turn kept no key");
	assert!(matches!(&kept, Event::Key(key) if key.code == KeyCode::PageDown));
	ui.app.turn(kept, &rx).unwrap();
	ui.draw();
	assert_eq!(cursors(&ui, 1), ["10"]);
	assert!(ui.app.kept().is_none());
}

#[test]
fn slow_layout_page() {
	let (k, esc) = (pressed(KeyCode::Char('k')), pressed(KeyCode::Esc));
	// Two stacked panes on the twelve tracks, with the focus on the lower
	// one. For move mode the upper pane is first made the taller of the two.
	let build = |test: &str, mode: char| {
		let mut ui = long_list(test);
		ui.resize(31, 20);
		ui.leader('s');
		ui.code(KeyCode::Enter);
		if mode == 'm' {
			ui.leader('r');
			ui.key('j');
			ui.key('j');
			ui.code(KeyCode::Esc);
		}
		ui.leader(mode);
		ui
	};

	// In resize mode `k` makes the focused pane a row taller, so it shows
	// seven tracks. In move mode `k` moves it to the upper place, where it
	// shows eight. Esc waits for the frame that draws the new layout, so the
	// page key behind it steps by those rows. The other pane's cursor stays.
	for (mode, at) in [('r', ["01", "08"]), ('m', ["09", "01"])] {
		let mut ui = build(&format!("slow_layout_page_{mode}"), mode);
		let mut alone = build(&format!("slow_layout_page_{mode}_alone"), mode);
		let waiting = [k.clone(), esc.clone(), pressed(KeyCode::PageDown)];
		let frames = slow(&mut ui, waiting);
		assert_eq!(
			(cursors(&ui, 1), frames),
			(at.map(String::from).to_vec(), 2)
		);
		// With a frame after each key it lands on the same row.
		alone.key('k');
		alone.code(KeyCode::Esc);
		alone.code(KeyCode::PageDown);
		assert_eq!(ui.buffer(), alone.buffer(), "{mode}");
	}
}

#[test]
fn slow_layout_held() {
	// Three stacked panes, each on a screen of its own, with the focus on
	// the lowest one.
	let build = |mode: char| {
		let mut ui = Ui::new(31, 61, quiet());
		for _ in 0..2 {
			ui.leader('s');
			ui.leader('n');
		}
		ui.leader(mode);
		ui
	};

	// A held `k` left eight presses waiting behind one frame. Each of them
	// changes the layout, and each but the first is a repeat that merges, so
	// none is kept for the next frame. In resize mode they are one step of
	// the divider, and in move mode one place up.
	for mode in ['r', 'm'] {
		let (mut ui, mut once) = (build(mode), build(mode));
		let before = ui.buffer();
		let left = turn(&mut ui, vec![pressed(KeyCode::Char('k')); 8]);
		assert!(ui.app.kept().is_none() && left == 0, "{mode}");
		once.key('k');
		assert_eq!(ui.buffer(), once.buffer(), "{mode}");
		assert_ne!(ui.buffer(), before, "{mode}");
		// A second step lands somewhere else, so the eight were not two.
		once.key('k');
		assert_ne!(ui.buffer(), once.buffer(), "{mode}");
	}
}

#[test]
fn slow_close_page() {
	// Two stacked panes. The upper one shows three of the twelve tracks.
	let build = |test: &str| {
		let mut ui = tall_list(test);
		ui.leader('s');
		ui
	};
	let (mut ui, mut alone) = (build("slow_close_page"), build("slow_close_page_alone"));
	assert_eq!(ui.rows()[6], "├─────────────────────────────┤");

	// The close leaves the upper pane the whole terminal. The page key waits
	// for the frame that draws it there, so it steps by nine rows and not by
	// three.
	let x = pressed(KeyCode::Char('x'));
	let frames = slow(&mut ui, [ctrl_w(), x, pressed(KeyCode::PageDown)]);
	assert_eq!((cursors(&ui, 1), frames), (vec!["10".to_string()], 2));
	alone.leader('x');
	alone.code(KeyCode::PageDown);
	assert_eq!(ui.buffer(), alone.buffer());
}

#[test]
fn slow_screen_page() {
	// A pane one step short of the browser, from either side, in two apps.
	// Neither has drawn the browser yet.
	let names: Vec<String> = (1..=12).map(|n| format!("{n:02}.mp3")).collect();
	let tracks: Vec<&str> = names.iter().map(String::as_str).collect();
	let build = |test: &str, key: char, steps: usize| {
		let (_, lists) = folders(test, &[("long", &tracks)]);
		let library = config::Library {
			path: None,
			playlists: Some(lists),
			defaulted: false,
		};
		let mut ui = Ui::new(31, 13, Settings { library, ..quiet() });
		ui.app.scan(None, None, ui.now);
		for _ in 0..steps {
			ui.leader(key);
		}
		ui
	};

	// The step puts the browser in the pane. Enter waits for the frame that
	// draws it, so the page key behind it steps by the nine rows the pane
	// shows and not by one.
	for (key, steps) in [('n', 1), ('p', 2)] {
		let mut ui = build(&format!("slow_screen_page_{key}"), key, steps);
		let mut alone = build(&format!("slow_screen_page_{key}_alone"), key, steps);
		let (step, enter) = (pressed(KeyCode::Char(key)), pressed(KeyCode::Enter));
		let waiting = [ctrl_w(), step, enter, pressed(KeyCode::PageDown)];
		let frames = slow(&mut ui, waiting);
		assert_eq!((cursors(&ui, 1), frames), (vec!["10".to_string()], 2));
		alone.leader(key);
		alone.code(KeyCode::Enter);
		alone.code(KeyCode::PageDown);
		assert_eq!(ui.buffer(), alone.buffer(), "{key}");
	}
}

#[test]
fn slow_drag_keeps() {
	// Now playing, and the far end of the player's handle.
	let mut ui = Ui::new(40, 20, quiet());
	let (player, sent) = mpsc::channel();
	ui.app.load(player, vec![]);
	assert_eq!(sent.try_iter().count(), 1);
	// A key held through a window's drag left eight presses waiting behind
	// one frame, with a resize after each.
	let drag = |key| vec![[pressed(KeyCode::Char(key)), Event::Resize]; 8].concat();

	// Forward keeps every press and reads no drawn size, so no press waits
	// for the frame a resize asks for. One turn sends all eight.
	let frames = slow(&mut ui, drag('l'));
	let sent: Vec<_> = sent.try_iter().collect();
	assert_eq!((sent, frames), (vec![Command::Forward; 8], 1));

	// A character held in an open find is text. That one turn types every
	// press, as a frame after each does.
	let mut ui = long_list("slow_drag_keeps");
	let mut alone = long_list("slow_drag_keeps_alone");
	ui.key('/');
	alone.key('/');
	let frames = slow(&mut ui, drag('a'));
	let row = format!("│{:29}│", "find: aaaaaaaa  0 of 12");
	assert_eq!((ui.rows()[1].clone(), frames), (row, 1));
	for _ in 0..8 {
		alone.key('a');
	}
	assert_eq!(ui.rows(), alone.rows());
}
