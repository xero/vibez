//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

// The scope's window is a port of cava at 73496b1: waveform_select of
// waveform.h. The rest is written for vibez.
//
// Copyright (c) 2015 Karl Stavestrand <karl@stavestrand.no>
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

use std::collections::VecDeque;

use super::{cava, levels::Levels, modes};

// One analyzer serves every pane at this many bars a channel, and a pane
// picks its own count from them by its width.
const BARS: usize = 128;

// The band the bars cover, in hertz, and cava's own noise reduction. A rate
// that can't hold the top cut-off gets one of its own, in `feed`.
const LOW: u32 = 50;
const HIGH: u32 = 10_000;
const NOISE_REDUCTION: f64 = 0.77;

// cava's linear equalizer is tuned for samples at 16-bit scale.
const SCALE: f64 = 32768.0;

// A bass level over this is a beat. projectM's notes call a level over 1.3
// very loud.
const BEAT: f64 = 1.3;

// The shortest time from one beat to the next, in seconds. A kick holds the
// level up for a few frames, and without the gap each of them would count.
const GAP: f64 = 10.0 / 60.0;

// How fast the glow of a beat fades, in seconds.
const FADE: f64 = 0.15;

// How many mono samples the scope keeps to pick its window from, at the
// least. `feed` keeps more at a rate whose trigger search is longer.
const MONO: usize = 16384;

// How many stereo pairs are kept, at the least. `feed` keeps more at a rate
// where Lorenz reads more.
const PAIRS: usize = 4096;

/// How many of the newest pairs the goniometer draws. The correlation and
/// the gain are taken over as many.
pub(super) const WINDOW: usize = 2048;

/// What the modes draw from: what the analyzer made of the latest samples.
/// It is plain data, so a test can build one by hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
	/// The sample rate, in hertz. It is 0 in an analyzer that has heard no
	/// sample, which is how a reader tells an idle one.
	pub rate: u32,
	/// The bars of the left channel and of the right, the lowest pitch
	/// first, each from 0 to 1. Autosens scales them, so they don't follow
	/// the volume.
	pub left: Vec<f64>,
	pub right: Vec<f64>,
	/// The bass, mid, and treble levels. Each floats around 1.
	pub levels: [f64; 3],
	/// The latest samples held a beat.
	pub beat: bool,
	/// How strong the beat effect is: 1 on a beat, fading to 0 after it.
	pub glow: f64,
	/// How long until the next beat may count, in seconds.
	pub hold: f64,
	/// The scope's window of mono samples, the oldest first.
	pub scope: Vec<f32>,
	/// What the scope and the goniometer multiply a sample by, so quiet and
	/// loud music both fill the pane.
	pub gain: f64,
	/// The newest stereo pairs, left then right, the oldest first.
	pub pairs: VecDeque<(f32, f32)>,
	/// How alike left and right are, from -1 for out of phase to 1 for
	/// mono.
	pub correlation: f64,
	/// The loudness that sizes the Lorenz curve, at 16-bit scale.
	pub loudness: f64,
	/// How far the Lorenz curve has turned about each of its two axes, in
	/// thousandths of a full turn.
	pub turn: (f64, f64),
}

impl Sound {
	/// Takes the bass level of a frame `dt` seconds long. A level over the
	/// beat's line is a beat once the last beat is far enough back. A beat
	/// lights the glow, and the glow fades after it.
	pub fn pulse(&mut self, bass: f64, dt: f64) {
		self.hold -= dt;
		self.beat = bass > BEAT && self.hold < 0.0;
		if self.beat {
			self.hold = GAP;
			self.glow = 1.0;
		} else {
			self.glow *= (-dt / FADE).exp();
		}
	}
}

// The parts of an analyzer that are built for one sample rate.
struct Tuned {
	// `None` at a rate so low that its top cut-off isn't over the low one,
	// or that one of its bars gets no FFT bin.
	plan: Option<cava::Plan>,
	levels: Levels,
}

/// Turns the samples the player plays into what the modes draw. One
/// analyzer serves every pane.
#[derive(Default)]
pub struct Analyzer {
	sound: Sound,
	tuned: Option<Tuned>,
	// The newest mono samples, the oldest first, and how many have come in
	// all.
	mono: VecDeque<f32>,
	heard: u64,
	// The scope's last trigger, counted in samples from the first one, and
	// how long ago it came, in seconds.
	trigger: Option<u64>,
	since: f64,
	// The loudness the gain follows.
	envelope: f64,
}

impl Analyzer {
	/// What the modes draw from.
	pub fn sound(&self) -> &Sound {
		&self.sound
	}

	/// Takes the next interleaved samples of a track, from -1 to 1. A new
	/// rate starts the analysis over. Mono counts as both left and right,
	/// and past two channels the first two do.
	pub fn feed(&mut self, rate: u32, channels: u16, samples: &[f32]) {
		let channels = usize::from(channels);
		if rate == 0 || channels == 0 || samples.len() < channels {
			return;
		}
		if rate != self.sound.rate || self.tuned.is_none() {
			*self = Self::default();
			self.sound.rate = rate;
			self.sound.gain = 1.0;
			// Long enough ago that the scope doesn't wait on a trigger.
			self.since = 1.0;
			// cava refuses a top cut-off over half the rate, and no source
			// names one to fall back to. A rate that can't hold `HIGH` gets
			// one hertz under its half, so a track at a low rate has bars
			// over nearly all the range it holds.
			let half = rate / 2;
			let high = if HIGH > half {
				half.saturating_sub(1)
			} else {
				HIGH
			};
			self.tuned = Some(Tuned {
				plan: cava::Plan::new(BARS, rate, 2, true, NOISE_REDUCTION, LOW, high),
				levels: Levels::new(rate),
			});
		}
		let Some(tuned) = &mut self.tuned else {
			return;
		};
		// A sample that isn't a number would never leave the smoothing.
		let clean = |sample: f32| if sample.is_finite() { sample } else { 0.0 };
		let right = usize::from(channels > 1);
		let pair = |frame: &[f32]| (clean(frame[0]), clean(frame[right]));
		let pairs: Vec<(f32, f32)> = samples.chunks_exact(channels).map(pair).collect();
		let dt = pairs.len() as f64 / f64::from(rate);
		let sound = &mut self.sound;

		if let Some(plan) = &mut tuned.plan {
			let scaled = |(l, r): &(f32, f32)| [f64::from(*l) * SCALE, f64::from(*r) * SCALE];
			let input: Vec<f64> = pairs.iter().flat_map(scaled).collect();
			let (left, right) = plan.execute(&input).split_at(BARS);
			sound.left.clear();
			sound.left.extend_from_slice(left);
			sound.right.clear();
			sound.right.extend_from_slice(right);
		}

		let mono = |(l, r): &(f32, f32)| (f64::from(*l) + f64::from(*r)) / 2.0;
		let mono: Vec<f64> = pairs.iter().map(mono).collect();
		sound.levels = tuned.levels.process(&mono, 1.0 / dt);
		sound.pulse(sound.levels[0], dt);

		// Both buffers grow with the rate, so each holds what its readers
		// ask for. `modes::turn` reads a twentieth of a second of pairs, and
		// `window` reads a window that long and its whole trigger search.
		let window = rate as usize / 20;
		let (kept, held) = (MONO.max(2 * window + 100), PAIRS.max(window));
		self.mono.extend(mono.iter().map(|sample| *sample as f32));
		self.heard += mono.len() as u64;
		self.mono.drain(..self.mono.len().saturating_sub(kept));
		sound.pairs.extend(&pairs);
		sound.pairs.drain(..sound.pairs.len().saturating_sub(held));

		// Master Pro Audio Analyzer's correlation: the sum of left times
		// right, over the root of the two channels' own sums of squares.
		let (mut lr, mut ll, mut rr) = (0.0, 0.0, 0.0);
		for (l, r) in sound.pairs.iter().rev().take(WINDOW) {
			let (l, r) = (f64::from(*l), f64::from(*r));
			lr += l * r;
			ll += l * l;
			rr += r * r;
		}
		sound.correlation = if ll * rr > 0.0 {
			(lr / (ll * rr).sqrt()).clamp(-1.0, 1.0)
		} else {
			0.0
		};

		let newest = self.mono.iter().rev().take(WINDOW);
		let peak = newest.fold(0.0, |peak: f64, sample| peak.max(f64::from(sample.abs())));
		modes::gain(peak, &mut self.envelope, &mut sound.gain, dt);
		sound.loudness = modes::turn(&sound.pairs, rate, dt, &mut sound.turn);
		self.window(dt);
	}

	// Picks the scope's window the way cava's waveform does. It shows 50 ms
	// of sound and starts them on a trigger, which it looks for through as
	// many samples again before the newest window. With no new trigger it
	// holds the window it has for 100 ms and then shows the newest.
	fn window(&mut self, dt: f64) {
		let window = self.sound.rate as usize / 20;
		let (lookback, len) = (window, self.mono.len());
		if window == 0 || len < window {
			return;
		}
		self.since += dt;
		let offset = len - window;
		let from = offset.saturating_sub(lookback + 100);
		let search = self.mono.range(from..=offset);
		let search: Vec<f64> = search.map(|sample| f64::from(*sample)).collect();
		let first = self.heard - len as u64;
		let found = cava::trigger(&search).map(|at| from + at);
		let start = match found {
			Some(at) if self.trigger.is_none_or(|last| first + at as u64 > last) => {
				self.trigger = Some(first + at as u64);
				self.since = 0.0;
				at
			}
			_ if self.since < 0.1 && !self.sound.scope.is_empty() => return,
			_ => offset,
		};
		self.sound.scope.clear();
		let shown = self.mono.range(start..start + window);
		self.sound.scope.extend(shown);
	}
}
