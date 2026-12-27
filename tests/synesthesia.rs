//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::f64::consts::PI;

use vibez::{
	art::{Depth, Rgb, Style},
	synesthesia::{self, Analyzer, Cell, Color, Grid, Look, Mode, Orientation, Sound, cava::Plan},
};

const COOL: [Rgb; 3] = [[0, 0, 96], [0, 128, 255], [200, 255, 255]];
const WARM: [Rgb; 2] = [[96, 0, 0], [255, 220, 0]];

fn look(mode: Mode, style: Style, gradient: &[Rgb]) -> Look<'_> {
	Look {
		mode,
		style,
		orientation: Orientation::Vertical,
		gradient,
		depth: Depth::Truecolor,
		aspect: 0.5,
	}
}

// What an analyzer makes of half a second of stereo sound at 60 frames a
// second, with a different chord on each side.
fn heard() -> Sound {
	let wave = |hz: f64, t: usize| (2.0 * PI * hz * t as f64 / 44100.0).sin();
	let mut analyzer = Analyzer::default();
	for frame in 0..30 {
		let frames = (frame * 735..(frame + 1) * 735).flat_map(|t| {
			let left = 0.5 * wave(110.0, t) + 0.2 * wave(3000.0, t);
			let right = 0.4 * wave(330.0, t) + 0.1 * wave(7000.0, t);
			[left as f32, right as f32]
		});
		analyzer.feed(44100, 2, &frames.collect::<Vec<_>>());
	}
	analyzer.sound().clone()
}

// A cell's two colors.
fn paint(cell: &Cell) -> (Option<Color>, Option<Color>) {
	(cell.fg, cell.bg)
}

fn loudest(bars: &[f64]) -> (usize, f64) {
	let louder = |a: (usize, f64), b: (usize, f64)| if b.1 > a.1 { b } else { a };
	bars.iter().copied().enumerate().fold((0, 0.0), louder)
}

#[test]
fn cava_blueprint() {
	// cava's own test, cavacore_test.c: 10 bars a channel, two channels at
	// 44100 Hz, autosens on, noise reduction 0.77, and 50 to 10000 Hz. It
	// runs 300 calls of 512 frames, a 200 Hz sine on the left and a 2000 Hz
	// one on the right, both at 20000.
	let left = [0.0, 0.0, 0.994, 0.004, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
	let right = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.683, 0.002, 0.0, 0.0];
	let mut plan = Plan::new(10, 44100, 2, true, 0.77, 50, 10000).unwrap();
	let sine = |hz: f64, t: usize| (2.0 * PI * hz / 44100.0 * t as f64).sin() * 20000.0;
	let mut bars = Vec::new();
	for call in 0..300 {
		let frames = (call * 512..(call + 1) * 512).flat_map(|t| [sine(200.0, t), sine(2000.0, t)]);
		bars = plan.execute(&frames.collect::<Vec<_>>()).to_vec();
	}
	assert_eq!(bars.len(), 20);
	// It rounds to a thousandth, then wants every bar within 2% of the
	// blueprint.
	for (bar, blueprint) in bars.iter().zip(left.iter().chain(&right)) {
		let bar = (bar * 1000.0).round() / 1000.0;
		let within = bar <= blueprint * 1.02 && bar >= blueprint * 0.98;
		assert!(within, "{bars:?}");
	}
}

// One row of the research's table of mono sines: 24 bars at 48000 Hz over
// 50 to 10000 Hz, 300 calls of 800 samples, which is five seconds at 60
// calls a second. At an amplitude of 20000 the sine's loudest bar is `bar`
// and ends at `value`.
fn autosens(hz: f64, bar: usize, value: f64) {
	// The table's four values run from 0.973 to 0.987, and cava's own test
	// allows 2% around a value.
	let band = 0.973 * 0.98..=0.987 * 1.02;
	for amplitude in [200.0, 2000.0, 20000.0, 32000.0] {
		let mut plan = Plan::new(24, 48000, 1, true, 0.77, 50, 10000).unwrap();
		let sine = |t: usize| (2.0 * PI * hz / 48000.0 * t as f64).sin() * amplitude;
		let run = |call: usize| -> Vec<f64> { (call * 800..(call + 1) * 800).map(sine).collect() };
		let heights: Vec<(usize, f64)> = (0..300)
			.map(|call| loudest(plan.execute(&run(call))))
			.collect();

		if amplitude == 20000.0 {
			let (at, last) = heights[299];
			let within = last <= value * 1.02 && last >= value * 0.98;
			assert!(at == bar && within, "{hz} Hz ends on bar {at} at {last}");
		}
		// Autosens holds the loudest bar under 1 by stepping the sensitivity
		// down each time the bar passes it, so the bar saws a few hundredths
		// under 1 and never rests on one height. Its mean is the height it
		// has settled at.
		let settled = &heights[150..];
		for (at, height) in settled {
			assert!(
				*at == bar && *height <= 1.0,
				"{hz} Hz at {amplitude}: bar {at}, {height}"
			);
		}
		let mean = settled.iter().map(|(_, height)| height).sum::<f64>() / settled.len() as f64;
		assert!(
			band.contains(&mean),
			"{hz} Hz at {amplitude} settles at {mean}"
		);
	}
}

#[test]
fn autosens_60_hz() {
	autosens(60.0, 1, 0.973);
}

#[test]
fn autosens_440_hz() {
	autosens(440.0, 9, 0.987);
}

#[test]
fn autosens_1000_hz() {
	autosens(1000.0, 13, 0.986);
}

#[test]
fn autosens_5000_hz() {
	autosens(5000.0, 20, 0.985);
}

// The research's kick track, mono at 48000 Hz: a kick every half second
// over a quiet pad and noise. A kick is 150 ms of a sine that sweeps from
// 110 Hz down to 50 and dies away. The pad is 440 Hz.
fn kicks(from: usize, count: usize) -> Vec<f32> {
	const RATE: f64 = 48000.0;
	let step = |seed: u64| {
		seed.wrapping_mul(6364136223846793005)
			.wrapping_add(1442695040888963407)
	};
	let mut seed = step(from as u64);
	let sample = |t: usize| {
		let since = (t % (RATE * 0.5) as usize) as f64 / RATE;
		let kick = if since < 0.15 {
			let phase = 2.0 * PI * (50.0 * since + 60.0 * 0.03 * (1.0 - (-since / 0.03).exp()));
			phase.sin() * 0.6 * (-since / 0.04).exp()
		} else {
			0.0
		};
		seed = step(seed);
		let noise = ((seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 0.02;
		(kick + 0.06 * (2.0 * PI * 440.0 * t as f64 / RATE).sin() + noise) as f32
	};
	(from..from + count).map(sample).collect()
}

#[test]
fn beat_fires_once_on_every_kick() {
	// Ten seconds at 60 frames a second, so a kick starts every 30 frames.
	let mut analyzer = Analyzer::default();
	let mut beats = Vec::new();
	for frame in 0..600 {
		analyzer.feed(48000, 1, &kicks(frame * 800, 800));
		if analyzer.sound().beat {
			beats.push(frame);
		}
	}
	let kicks: Vec<usize> = (0..600).step_by(30).collect();
	assert_eq!(beats, kicks);
}

#[test]
fn low_rate() {
	// What `analyzer.rs` builds its bars with: 128 bars a channel, two
	// channels, autosens on, noise reduction 0.77, 50 to 10000 Hz, and
	// samples at 16-bit scale. cava refuses a top cut-off over half the
	// rate, so a rate that can't hold 10000 Hz gets one hertz under its
	// half, the half rounded down as cava's own check rounds it. From
	// 20000 Hz up the 10000 fits.
	let rates = [
		(8000, 3999),
		(11025, 5511),
		(16000, 7999),
		(19999, 9998),
		(20000, 10000),
		(22050, 10000),
		(44100, 10000),
	];
	for (rate, high) in rates {
		// One second at 60 events a second of a tone at nine tenths of
		// the top cut-off, the same on both sides. A plan built by hand
		// with that cut-off hears the same samples.
		let hz = 0.9 * f64::from(high);
		let tone = |t: usize| (0.5 * (2.0 * PI * hz * t as f64 / f64::from(rate)).sin()) as f32;
		let mut analyzer = Analyzer::default();
		let mut plan = Plan::new(128, rate, 2, true, 0.77, 50, high).unwrap();
		let mut bars = Vec::new();
		let frames = rate as usize / 60;
		for event in 0..60 {
			let samples: Vec<f32> = (event * frames..(event + 1) * frames)
				.flat_map(|t| [tone(t); 2])
				.collect();
			analyzer.feed(rate, 2, &samples);
			let scaled: Vec<f64> = samples.iter().map(|s| f64::from(*s) * 32768.0).collect();
			bars = plan.execute(&scaled).to_vec();
		}
		// Every bar of both channels is the hand-built plan's, so the
		// analyzer's top cut-off is that plan's. A cut-off one hertz off
		// gives other bars.
		let sound = analyzer.sound();
		assert_eq!(sound.left.len(), 128, "{rate} Hz");
		assert_eq!(sound.right.len(), 128, "{rate} Hz");
		assert!(sound.left == bars[..128], "{rate} Hz");
		assert!(sound.right == bars[128..], "{rate} Hz");
		// The tone sits near the top of the band, so the loudest bar is one
		// of the top eighth.
		let (at, height) = loudest(&sound.left);
		assert!(at >= 112, "{rate} Hz: bar {at} at {height}");
	}
}

#[test]
fn low_rate_bins() {
	// The plan `analyzer.rs` builds at a rate under 20000 Hz, as `low_rate`
	// has it, and a short block of a tone at nine tenths of its top
	// cut-off, the same on both sides.
	let high = |rate: u32| (rate / 2).saturating_sub(1);
	let tone = |rate: u32| -> Vec<f32> {
		let step = 2.0 * PI * 0.9 * f64::from(high(rate)) / f64::from(rate);
		let side = |t: u32| (0.5 * (step * f64::from(t)).sin()) as f32;
		(0..64).flat_map(|t| [side(t); 2]).collect()
	};
	// A bar that isn't a number is in no range.
	let whole = |bar: &f64| (0.0..=1.0).contains(bar);

	// Every rate that gets a plan gives whole bars from the first call on.
	// A plan with a bar that has no FFT bin gives that bar no number.
	let mut broken = Vec::new();
	for rate in 1..=2000 {
		let Some(mut plan) = Plan::new(128, rate, 2, true, 0.77, 50, high(rate)) else {
			continue;
		};
		let block: Vec<f64> = tone(rate).iter().map(|s| f64::from(*s) * 32768.0).collect();
		if !plan.execute(&block).iter().all(whole) {
			broken.push(rate);
		}
	}
	assert!(broken.is_empty(), "{broken:?}");

	// One sample event through the analyzer. 105 and 237 Hz leave a bar with
	// no bin, so they have no bars, as a rate too low for any plan has none.
	// 134 and 238 Hz give every bar a bin and have all 128 a channel.
	for (rate, bars) in [(105, 0), (134, 128), (237, 0), (238, 128)] {
		let mut analyzer = Analyzer::default();
		analyzer.feed(rate, 2, &tone(rate));
		let sound = analyzer.sound();
		assert_eq!(sound.left.len(), bars, "{rate} Hz");
		assert_eq!(sound.right.len(), bars, "{rate} Hz");
		let mut all = sound.left.iter().chain(&sound.right);
		assert!(all.all(whole), "{rate} Hz");
	}
}

#[test]
fn high_rate() {
	// A tenth of a second of a constant signal at 60 events a second.
	// Lorenz's loudness is the mean size of the newest twentieth of a second
	// of samples, so it is the same at any rate.
	let heard = |rate: u32| {
		let mut analyzer = Analyzer::default();
		for _ in 0..6 {
			analyzer.feed(rate, 2, &vec![0.5; rate as usize / 60 * 2]);
		}
		analyzer.sound().clone()
	};
	let loudness = heard(44100).loudness;
	assert!(loudness > 0.0);
	for rate in [96000u32, 192000, 384000] {
		let sound = heard(rate);
		let off = (sound.loudness / loudness - 1.0).abs();
		assert!(off < 0.01, "{rate} Hz: {} of {loudness}", sound.loudness);
		// The scope shows a twentieth of a second.
		let window = rate as usize / 20;
		assert_eq!(sound.scope.len(), window, "{rate} Hz");

		// The scope starts its window on a trigger, a rising edge. It looks
		// for one through as many samples as the window before the newest
		// window, and the trigger's filter warms up on 100 more before
		// those. This signal has one edge, 300 samples into that search:
		// low before it, a mark of 500 high samples from it, and a lower
		// level after. One event holds it all, so the search runs once.
		// Only a search of the whole length finds the edge, and then the
		// scope starts on it. A shorter one shows the newest window, which
		// holds none of the mark.
		let search = 2 * window + 100;
		let edge = 1000 + 300;
		let level = |t: usize| match t {
			t if t < edge => -0.5,
			t if t < edge + 500 => 0.9,
			_ => 0.3,
		};
		let samples: Vec<f32> = (0..1000 + search).flat_map(|t| [level(t); 2]).collect();
		let mut analyzer = Analyzer::default();
		analyzer.feed(rate, 2, &samples);
		let scope = &analyzer.sound().scope;
		assert_eq!(scope.len(), window, "{rate} Hz");
		assert!(scope[..500].iter().all(|s| *s == 0.9), "{rate} Hz");
		assert!(scope[500..].iter().all(|s| *s == 0.3), "{rate} Hz");
	}
}

#[test]
fn draws_every_mode_in_every_style_at_any_size() {
	let sound = heard();
	let sizes = [
		(0, 0),
		(0, 9),
		(9, 0),
		(1, 1),
		(1, 2),
		(2, 1),
		(3, 3),
		(7, 5),
		(80, 24),
		(201, 51),
	];
	for (mode, style) in Mode::ALL.iter().flat_map(|m| Style::ALL.map(|s| (*m, s))) {
		for (cols, rows) in sizes {
			// A grid holds exactly the cells of its area, so no mode can
			// write outside it.
			let grid = synesthesia::draw(&sound, &look(mode, style, &COOL), cols, rows);
			let area = (grid.cols, grid.rows, grid.cells.len());
			assert_eq!(area, (cols, rows, cols * rows), "{mode:?} {style:?}");
			let drawn = grid.cells.iter().any(|cell| *cell != Cell::BLANK);
			assert!(
				!drawn || cols * rows > 1,
				"{mode:?} {style:?} {cols}x{rows}"
			);
			// With room, every mode has something to show.
			assert!(drawn || cols < 80, "{mode:?} {style:?} {cols}x{rows}");
		}

		// In 256 colors no cell carries an RGB color.
		let indexed = Look {
			depth: Depth::Indexed,
			..look(mode, style, &COOL)
		};
		let grid = synesthesia::draw(&sound, &indexed, 40, 12);
		let colors = grid.cells.iter().flat_map(|cell| [cell.fg, cell.bg]);
		let colors: Vec<Color> = colors.flatten().collect();
		let all = colors.iter().all(|c| matches!(c, Color::Indexed(_)));
		assert!(all && !colors.is_empty(), "{mode:?} {style:?}");
	}
}

// A timing check means nothing in a debug build, so the plain suite leaves
// this out. `cargo test --release --test synesthesia -- --ignored cost_256`
// runs it.
#[test]
#[ignore = "times a frame, which only a release build can answer"]
fn cost_256() {
	// LED in braille colors every cell of the pane, so it looks up the most
	// colors of any mode. The pane is a large terminal's, 400 by 110.
	let sound = heard();
	let truecolor = look(Mode::Led, Style::Braille, &COOL);
	let indexed = Look {
		depth: Depth::Indexed,
		..truecolor
	};
	let (cols, rows) = (400, 110);

	// Every color is the entry `art::xterm` picks for the color the same
	// cell has in truecolor.
	let entry = |color: Option<Color>| match color {
		Some(Color::Rgb(color)) => Some(Color::Indexed(vibez::art::xterm(color))),
		other => other,
	};
	let grid = synesthesia::draw(&sound, &indexed, cols, rows);
	let full = synesthesia::draw(&sound, &truecolor, cols, rows);
	assert!(full.cells.iter().all(|cell| cell.fg.is_some()));
	for (at, (cell, full)) in grid.cells.iter().zip(&full.cells).enumerate() {
		assert_eq!(paint(cell), (entry(full.fg), entry(full.bg)), "cell {at}");
	}

	// At 60 frames a second a frame has 16.67 ms. The mean of 20 frames
	// fits in it.
	let start = std::time::Instant::now();
	for _ in 0..20 {
		std::hint::black_box(synesthesia::draw(&sound, &indexed, cols, rows));
	}
	let mean = start.elapsed() / 20;
	let budget = std::time::Duration::from_micros(16_670);
	assert!(mean < budget, "a frame takes {mean:?}");
}

#[test]
fn indexed_xterm() {
	// Each leg of this gradient changes one channel. A frame then holds
	// colors that differ in one channel alone, so a lookup that mixes up two
	// of them hands a cell the wrong entry. Mirror and bars together hold
	// such a pair for each of the three channels.
	const LEGS: [Rgb; 4] = [[0, 0, 0], [255, 0, 0], [255, 255, 0], [255, 255, 255]];
	let sound = heard();
	// Every color is the entry `art::xterm` picks for the color the same
	// cell has in truecolor.
	let entry = |color: Option<Color>| match color {
		Some(Color::Rgb(color)) => Some(Color::Indexed(vibez::art::xterm(color))),
		other => other,
	};
	for (mode, style) in [Mode::Mirror, Mode::Bars]
		.iter()
		.flat_map(|m| Style::ALL.map(|s| (*m, s)))
	{
		let truecolor = look(mode, style, &LEGS);
		let indexed = Look {
			depth: Depth::Indexed,
			..truecolor
		};
		let grid = synesthesia::draw(&sound, &indexed, 40, 12);
		let full = synesthesia::draw(&sound, &truecolor, 40, 12);
		assert!(
			full.cells.iter().any(|cell| cell.fg.is_some()),
			"{mode:?} {style:?}"
		);
		for (at, (cell, full)) in grid.cells.iter().zip(&full.cells).enumerate() {
			let entries = (entry(full.fg), entry(full.bg));
			assert_eq!(paint(cell), entries, "{mode:?} {style:?} cell {at}");
		}
	}
}

#[test]
fn glow_lights_the_crests_and_widens_the_ring() {
	// The same bars under two bass levels: a kick's, far over the beat's
	// line, and the level between kicks, far under it.
	let ramp: Vec<f64> = (1..=32).map(|bar| f64::from(bar) / 40.0).collect();
	let bars = Sound {
		left: ramp.clone(),
		right: ramp,
		..Sound::default()
	};
	let level = |sound: &Sound, bass: f64| {
		let mut sound = sound.clone();
		sound.pulse(bass, 1.0 / 60.0);
		sound
	};
	let (over, under) = (level(&bars, 8.65), level(&bars, 0.3));
	assert!(over.beat && !under.beat);

	let (cols, rows) = (64, 16);
	for style in Style::ALL {
		let lit = synesthesia::draw(&over, &look(Mode::Bars, style, &COOL), cols, rows);
		let dark = synesthesia::draw(&under, &look(Mode::Bars, style, &COOL), cols, rows);
		let mut crests = 0;
		for col in 0..cols {
			let column = |grid: &Grid| -> Vec<Cell> {
				(0..rows).map(|row| grid.cells[row * cols + col]).collect()
			};
			let (lit, dark) = (column(&lit), column(&dark));
			// A bar's crest is its topmost cell.
			let Some(crest) = dark.iter().position(|cell| *cell != Cell::BLANK) else {
				continue;
			};
			crests += 1;
			assert_ne!(paint(&lit[crest]), paint(&dark[crest]), "{style:?} {col}");
			let under_crest = lit[crest + 1..].iter().zip(&dark[crest + 1..]);
			for (lit, dark) in under_crest {
				assert_eq!(paint(lit), paint(dark), "{style:?} {col}");
			}
		}
		assert!(crests >= cols / 2, "{style:?}");
	}

	// With no bars the radial mode draws its inner ring alone. The mean
	// distance of the ring's cells from the middle is its radius, in cell
	// heights, a cell being half as wide as it is high.
	let radius = |sound: &Sound, style: Style| {
		let grid = synesthesia::draw(sound, &look(Mode::Radial, style, &COOL), 60, 30);
		let lit = (0..grid.cells.len()).filter(|at| grid.cells[*at] != Cell::BLANK);
		let from_middle = |at: usize| {
			let (col, row) = ((at % 60) as f64, (at / 60) as f64);
			((col + 0.5) * 0.5 - 15.0).hypot(row + 0.5 - 15.0)
		};
		let ring: Vec<f64> = lit.map(from_middle).collect();
		assert!(ring.len() >= 8, "{style:?}");
		ring.iter().sum::<f64>() / ring.len() as f64
	};
	let silence = Sound::default();
	let (over, under) = (level(&silence, 8.65), level(&silence, 0.3));
	for style in Style::ALL {
		let (wide, narrow) = (radius(&over, style), radius(&under, style));
		assert!(wide > narrow + 0.5, "{style:?}: {wide} and {narrow}");
	}
}

#[test]
fn gradient_colors_every_mode() {
	let sound = heard();
	for (mode, style) in Mode::ALL.iter().flat_map(|m| Style::ALL.map(|s| (*m, s))) {
		let cool = synesthesia::draw(&sound, &look(mode, style, &COOL), 80, 24);
		let warm = synesthesia::draw(&sound, &look(mode, style, &WARM), 80, 24);
		let colors = |grid: &Grid| -> Vec<_> { grid.cells.iter().map(paint).collect() };
		assert_ne!(colors(&cool), colors(&warm), "{mode:?} {style:?}");
	}

	// 64 bars with one at full height. Every style draws that bar in column
	// 18: a style with two dots across a cell draws all 64, and one with a
	// single dot draws the louder of each two.
	let mut bars = vec![0.2; 64];
	bars[18] = 1.0;
	let sound = Sound {
		left: bars.clone(),
		right: bars,
		..Sound::default()
	};
	for mode in [Mode::Bars, Mode::Led] {
		for (style, gradient) in Style::ALL
			.iter()
			.flat_map(|s| [(*s, &COOL[..]), (*s, &WARM[..])])
		{
			let grid = synesthesia::draw(&sound, &look(mode, style, gradient), 64, 12);
			let last = gradient.last().copied().map(Color::Rgb);
			let top = grid.cells[..64].iter();
			let loud: Vec<usize> = top
				.enumerate()
				.filter(|(_, cell)| cell.fg == last || cell.bg == last)
				.map(|(col, _)| col)
				.collect();
			assert_eq!(loud, [18], "{mode:?} {style:?}");
		}
	}
}

#[test]
fn orientation_turns_the_goniometer_a_quarter_turn() {
	// A stereo sound whose sides differ in level and in phase, which draws
	// a tilted ellipse.
	let pair = |at: usize| {
		let angle = at as f64 / 2048.0 * 2.0 * PI;
		(
			(0.8 * angle.sin()) as f32,
			(0.4 * (angle + 1.0).sin()) as f32,
		)
	};
	let sound = Sound {
		pairs: (0..2048).map(pair).collect(),
		gain: 1.0,
		correlation: 0.5,
		..Sound::default()
	};
	// The bottom row is the meter's, and the rows over it hold the picture.
	// A cell is `ASPECT` wide and 1 high, and the picture turns about the
	// middle of its rows.
	const ASPECT: f64 = 0.5;
	let (cols, rows) = (61, 31);
	let (cx, cy) = (cols as f64 * ASPECT / 2.0, rows as f64 / 2.0);
	for style in Style::ALL {
		let drawn = |orientation: Orientation| -> Vec<bool> {
			let look = Look {
				orientation,
				..look(Mode::Goniometer, style, &COOL)
			};
			let grid = synesthesia::draw(&sound, &look, cols, rows + 1);
			let picture = grid.cells[..cols * rows].iter();
			picture.map(|cell| *cell != Cell::BLANK).collect()
		};
		let upright = drawn(Orientation::Vertical);
		let flat = drawn(Orientation::Horizontal);
		assert_ne!(upright, flat, "{style:?}");
		assert!(
			upright.iter().filter(|lit| **lit).count() >= 20,
			"{style:?}"
		);

		// Whether `picture` has a lit cell that touches the box from `x`
		// to `x` plus `w` and from `y` to `y` plus `h`. A turned cell
		// doesn't land on one cell of the turned grid, and the box is the
		// rounding that leaves.
		let touches = |picture: &[bool], (x, y, w, h): (f64, f64, f64, f64)| {
			let across = (x / ASPECT).floor() as usize..=((x + w) / ASPECT).floor() as usize;
			let down = y.floor() as usize..=(y + h).floor() as usize;
			let mut cells = down.flat_map(|row| across.clone().map(move |col| (col, row)));
			cells.any(|(col, row)| col < cols && row < rows && picture[row * cols + col])
		};
		// A quarter turn to the right takes the top of the upright picture
		// to the right side of the flat one. Every lit cell of each picture
		// has its turned place lit in the other.
		for at in (0..cols * rows).filter(|at| upright[*at]) {
			let (x, y) = ((at % cols) as f64 * ASPECT, (at / cols) as f64);
			let turned = (cx + cy - y - 1.0, cy - cx + x, 1.0, ASPECT);
			assert!(touches(&flat, turned), "{style:?} upright {at}");
		}
		for at in (0..cols * rows).filter(|at| flat[*at]) {
			let (x, y) = ((at % cols) as f64 * ASPECT, (at / cols) as f64);
			let turned = (cx - cy + y, cx + cy - x - ASPECT, 1.0, ASPECT);
			assert!(touches(&upright, turned), "{style:?} flat {at}");
		}
	}
}

#[test]
fn mode_names_and_steps() {
	let names = [
		"bars",
		"mirror",
		"scope",
		"radial",
		"led",
		"goniometer",
		"lorenz",
	];
	assert_eq!(Mode::ALL.map(Mode::name), names);
	assert_eq!(Mode::default(), Mode::Bars);
	assert_eq!(Mode::Lorenz.step(true), Mode::Bars);
	assert_eq!(Mode::Bars.step(false), Mode::Lorenz);
	assert_eq!(Mode::Scope.step(true), Mode::Radial);
	assert_eq!(Orientation::default().name(), "vertical");
	assert_eq!(Orientation::Vertical.flip().name(), "horizontal");
	assert_eq!(Orientation::Horizontal.flip(), Orientation::Vertical);
}
