//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{
	fs,
	num::NonZeroU32,
	path::Path,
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

/// Settings with no alert and no animation, for tests about neither.
fn quiet() -> Settings {
	Settings {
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
		"│now playing                  │album art     │visualizer    │",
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
			"│album art                    │now playing   │visualizer    │",
			"│                             │              │              │",
			"│                             │              │              │",
			"└─────────────────────────────┴──────────────┴──────────────┘",
		]
	);
	assert_eq!(ui.lit(&tops), [false, true, false]);
	ui.code(KeyCode::Right);
	let end = [
		"┌─────────────────────────────┬──────────────┬──────────────┐",
		"│album art                    │visualizer    │now playing   │",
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
			"│                   │visualizer         │",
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
		"playlist browser",
		"visualizer",
		"album art",
		"now playing",
	] {
		ui.leader('n');
		shows(&ui, name);
	}
	for name in [
		"album art",
		"visualizer",
		"playlist browser",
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
		"│                │ é.wav: bad │",
		"└────────────────┴────────────┘",
	];
	error(&mut ui, "é.wav: bad");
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
	error(&mut ui, "é.wav: bad");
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
	error(&mut ui, "é.wav: bad");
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
	// and shift one cell every 100 ms. The sides stay solid.
	let mut ui = Ui::new(
		16,
		5,
		Settings {
			alert: no_alert.clone(),
			..Settings::default()
		},
	);
	assert_eq!(ui.rows(), solid);
	ui.leader('f');
	let frame = |ui: &Ui, top: &str, bottom: &str| {
		let rows = ui.rows();
		assert_eq!((rows[0].as_str(), rows[4].as_str()), (top, bottom));
		assert_eq!(rows[1..4], *middle);
	};
	frame(&ui, "┌┄─────┄────┄──┐", "└┄─────┄────┄──┘");
	ui.wait(99);
	frame(&ui, "┌┄─────┄────┄──┐", "└┄─────┄────┄──┘");
	ui.wait(1);
	frame(&ui, "┌─┄─────┄────┄─┐", "└─┄─────┄────┄─┘");
	ui.wait(100);
	frame(&ui, "┌──┄─────┄────┄┐", "└──┄─────┄────┄┘");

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
			"│ playlist brows │",
			"│                │",
			"│                │",
			"│                │",
			"└────────────────┘",
		]
	);
}

#[test]
fn config() {
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("config");
	fs::create_dir_all(&dir).unwrap();

	// With no file, every key takes its default.
	let defaults = Settings {
		pane: Pane { padding: 0 },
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

	// With no track and no error the pane holds the placeholder.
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
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("media_config");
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

	// An unknown key under either new table is still an error.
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
