//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::f64::consts::PI;

use vibez::synesthesia::cava::Plan;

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
