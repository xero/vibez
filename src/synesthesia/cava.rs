//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

// A port of cava at 73496b1: the core of cavacore.c in its linear scaling,
// and the trigger of waveform.h. The steps, their order, and the float
// widths are the C's, so the bars match cava's own reference answer.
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

use std::{f64::consts::PI, sync::Arc};

use rustfft::{Fft, FftPlanner, num_complex::Complex};

// Bars that start under this many hertz read the longer transform.
const BASS_CUT_OFF: f32 = 100.0;

// One of a plan's two transforms: its Hann window and the buffers a run
// needs.
struct Transform {
	fft: Arc<dyn Fft<f64>>,
	window: Vec<f64>,
	buffer: Vec<Complex<f64>>,
	scratch: Vec<Complex<f64>>,
}

impl Transform {
	fn new(planner: &mut FftPlanner<f64>, size: usize) -> Self {
		let fft = planner.plan_fft_forward(size);
		let hann = |i: usize| 0.5 * (1.0 - (2.0 * PI * i as f64 / (size as f64 - 1.0)).cos());
		Self {
			window: (0..size).map(hann).collect(),
			buffer: vec![Complex::default(); size],
			scratch: vec![Complex::default(); fft.get_inplace_scratch_len()],
			fft,
		}
	}

	// Leaves the spectrum of one channel's newest samples in `buffer`. The
	// channel's samples sit `step` apart in `input`, from `first` on.
	fn run(&mut self, input: &[f64], step: usize, first: usize) {
		let samples = input.iter().skip(first).step_by(step);
		for ((slot, window), sample) in self.buffer.iter_mut().zip(&self.window).zip(samples) {
			*slot = Complex::new(window * sample, 0.0);
		}
		self.fft
			.process_with_scratch(&mut self.buffer, &mut self.scratch);
	}

	// The sum of the magnitudes of bins `lower` to `upper`, both included.
	// The C reads past its spectrum when a cut-off lands over the half, and
	// here a bin that isn't there adds nothing.
	fn sum(&self, lower: i32, upper: i32) -> f64 {
		let half = self.buffer.len() / 2;
		let bins = (lower..=upper).filter_map(|bin| usize::try_from(bin).ok());
		bins.filter(|bin| *bin <= half)
			.map(|bin| self.buffer[bin].norm())
			.sum()
	}
}

/// cava's analyzer for one sample rate and channel count. `execute` turns
/// new samples into bars.
pub struct Plan {
	bars: usize,
	channels: usize,
	rate: u32,
	autosens: bool,
	noise_reduction: f64,
	sens: f64,
	sens_init: bool,
	framerate: f64,
	frame_skip: f64,
	// How many of the lowest bars read the bass transform.
	bass_bars: usize,
	lower: Vec<i32>,
	upper: Vec<i32>,
	eq: Vec<f64>,
	bass: Transform,
	mid: Transform,
	// The newest samples of every channel, the newest first.
	input: Vec<f64>,
	fall: Vec<f64>,
	mem: Vec<f64>,
	peak: Vec<f64>,
	prev: Vec<f64>,
	out: Vec<f64>,
}

impl Plan {
	/// A plan for `bars` bars a channel between the `low` and `high` cut-offs,
	/// in hertz. `noise_reduction` runs from 0 to 1. `None` for the settings
	/// cava refuses: a channel count other than 1 or 2, no rate, no bars or
	/// more than the shorter transform has bins, a cut-off under 1, a low
	/// cut-off at or over the high one, and a high one over half the rate.
	/// `None` too for a band that leaves a bar with no bin, which cava
	/// takes.
	pub fn new(
		bars: usize,
		rate: u32,
		channels: usize,
		autosens: bool,
		noise_reduction: f64,
		low: u32,
		high: u32,
	) -> Option<Self> {
		let size: usize = 512
			* match rate {
				0..=8125 => 1,
				8126..=16250 => 2,
				16251..=32500 => 4,
				32501..=75000 => 8,
				75001..=150000 => 16,
				150001..=300000 => 32,
				300001..=705600 => 64,
				_ => 128,
			};
		let bass_size = size * 2;
		let refused = !(1..=2).contains(&channels)
			|| rate < 1
			|| bars < 1
			|| bars > size / 2 + 1
			|| low < 1
			|| high < 1
			|| low >= high
			|| high > rate / 2;
		if refused {
			return None;
		}

		let (half, bass_half) = ((size / 2) as i32, (bass_size / 2) as i32);
		let mut lower = vec![0i32; bars + 1];
		let mut upper = vec![0i32; bars + 1];
		let mut cut_off = vec![0f32; bars + 1];
		let steps = bars as f32 + 1.0;
		// It spreads the bars over the band on a log scale.
		let frequency_constant =
			f64::from(low as f32 / high as f32).log10() / f64::from(1.0 / steps - 1.0);
		let min_bandwidth = (rate / bass_size as u32) as f32;
		let mut bass_bars = 0;
		let mut first_bar = true;
		for n in 0..=bars {
			let coefficient =
				-frequency_constant + f64::from((n as f32 + 1.0) / steps) * frequency_constant;
			cut_off[n] = (f64::from(high) * 10f64.powf(coefficient)) as f32;
			if n > 0 && cut_off[n - 1] >= cut_off[n] {
				cut_off[n] = cut_off[n - 1] + min_bandwidth;
			}
			// Over half the rate, as Nyquist has it.
			let relative = cut_off[n] / (rate / 2) as f32;
			if cut_off[n] < BASS_CUT_OFF {
				lower[n] = ((relative * bass_half as f32) as i32).min(bass_half);
				bass_bars += 1;
				if bass_bars > 1 {
					first_bar = false;
				}
			} else {
				lower[n] = ((relative * half as f32).ceil() as i32).min(half);
				first_bar = n == bass_bars;
				if first_bar && n > 0 {
					upper[n - 1] = (relative * bass_half as f32 - 1.0) as i32;
				}
			}
			if n > 0 {
				if !first_bar {
					upper[n - 1] = lower[n] - 1;
					// A log scale clumps in the bass, so a bar that would
					// start no higher than the one under it moves up a bin
					// while there is room.
					let top = if n < bass_bars { bass_half } else { half };
					if lower[n] <= lower[n - 1] && lower[n - 1] < top {
						lower[n] = lower[n - 1] + 1;
						upper[n - 1] = lower[n] - 1;
					}
				} else if upper[n - 1] < lower[n - 1] {
					upper[n - 1] = lower[n - 1] + 1;
				}
			}
			// The cut-off the bar really has, now that it sits on a bin.
			let top = if n < bass_bars { bass_size } else { size };
			cut_off[n] = lower[n] as f32 / (top as f32 / 2.0) * (rate as f32 / 2.0);
		}
		// This refusal isn't cava's. At a very low rate the bars reach the
		// top bin before they run out, and a bar from there on has no bin.
		// Its mean below would divide by none and make a bar that isn't a
		// number.
		if (0..bars).any(|n| upper[n] < lower[n]) {
			return None;
		}

		// The transforms give very large numbers, and the constant brings
		// them down. The power lifts the treble, and the last division turns
		// a bar's sum into a mean.
		let eq = |n: usize| {
			let top = if n < bass_bars { bass_size } else { size };
			1.0 / 2f64.powi(28) * f64::from(cut_off[n + 1]).powf(0.85)
				/ (top as f64).log2()
				/ f64::from(upper[n] - lower[n] + 1)
		};
		let eq = (0..bars).map(eq).collect();
		let mut planner = FftPlanner::new();
		let state = || vec![0.0; bars * channels];
		Some(Self {
			bars,
			channels,
			rate,
			autosens,
			noise_reduction,
			sens: 1.0,
			sens_init: true,
			framerate: 75.0,
			frame_skip: 1.0,
			bass_bars,
			lower,
			upper,
			eq,
			bass: Transform::new(&mut planner, bass_size),
			mid: Transform::new(&mut planner, size),
			input: vec![0.0; bass_size * channels],
			fall: state(),
			mem: state(),
			peak: state(),
			prev: state(),
			out: state(),
		})
	}

	/// Takes new interleaved samples at 16-bit scale, left first, and gives
	/// the bars: every bar of the left channel from the lowest up, then
	/// every bar of the right. With autosens on no bar passes 1. A call
	/// keeps no more samples than the longer transform holds and drops the
	/// rest, as cava does.
	pub fn execute(&mut self, input: &[f64]) -> &[f64] {
		let new = input.len().min(self.input.len());
		let mut silence = true;
		if new > 0 {
			// A running guess at how often the calls come, which the
			// smoothing and autosens scale by. cava's own note has it a
			// tenth high at 60 calls a second.
			self.framerate -= self.framerate / 64.0;
			self.framerate +=
				f64::from(self.rate) * self.frame_skip / (new / self.channels) as f64 / 64.0;
			self.frame_skip = 1.0;
			let kept = self.input.len() - new;
			self.input.copy_within(..kept, new);
			for (slot, sample) in self.input[..new].iter_mut().rev().zip(input) {
				*slot = *sample;
				silence &= *sample == 0.0;
			}
		} else {
			self.frame_skip += 1.0;
		}

		for channel in 0..self.channels {
			// The input lies newest first, which turns each pair around:
			// the right channel sits on the even places.
			let first = self.channels - 1 - channel;
			self.bass.run(&self.input, self.channels, first);
			self.mid.run(&self.input, self.channels, first);
			for n in 0..self.bars {
				let transform = if n < self.bass_bars {
					&self.bass
				} else {
					&self.mid
				};
				self.out[n + channel * self.bars] =
					transform.sum(self.lower[n], self.upper[n]) * self.eq[n];
			}
		}

		if self.autosens {
			self.out.iter_mut().for_each(|bar| *bar *= self.sens);
		}
		let framerate_mod = 66.0 / self.framerate;
		let gravity_mod = framerate_mod.powf(2.5) * 2.0 / self.noise_reduction;
		let integral_mod = framerate_mod.powf(0.1);
		let mut overshoot = false;
		for (n, bar) in self.out.iter_mut().enumerate() {
			// A falling bar drops from its peak faster and faster.
			if *bar < self.prev[n] && self.noise_reduction > 0.1 {
				*bar = self.peak[n] * (1.0 - self.fall[n] * self.fall[n] * gravity_mod);
				*bar = bar.max(0.0);
				self.fall[n] += 0.028;
			} else {
				self.peak[n] = *bar;
				self.fall[n] = 0.0;
			}
			self.prev[n] = *bar;
			// The integral: each bar keeps a share of what it held.
			*bar += self.mem[n] * self.noise_reduction / integral_mod;
			self.mem[n] = *bar;
			if self.autosens && *bar > 1.0 {
				overshoot = true;
				*bar = 1.0;
			}
		}

		// Autosens: the sensitivity creeps up while there is sound, fast
		// until the first overshoot, and steps down on every overshoot.
		if self.autosens {
			if overshoot {
				self.sens *= 1.0 - 0.02 * framerate_mod;
				self.sens_init = false;
			} else if !silence {
				self.sens *= 1.0 + 0.001 * framerate_mod;
				if self.sens_init {
					self.sens *= 1.0 + 0.1 * framerate_mod;
				}
			}
		}
		&self.out
	}
}

/// The place in `samples` where cava's waveform starts its window, which
/// holds a steady tone still: the last rising crossing of a low-passed copy
/// of the signal, armed only once that copy has dipped under a tenth of its
/// peak. `None` with no crossing, or with too few samples to warm the
/// filter up.
pub(super) fn trigger(samples: &[f64]) -> Option<usize> {
	const WARMUP: usize = 100;
	if samples.len() <= WARMUP {
		return None;
	}
	let (mut y, mut peak) = (0.0f64, 0.0f64);
	for sample in samples {
		y += 0.05 * (sample - y);
		peak = peak.max(y.abs());
	}
	let (mut y, mut armed, mut trigger, mut last_negative) = (0.0, false, None, None);
	for (at, &sample) in samples.iter().enumerate() {
		y += 0.05 * (sample - y);
		if at < WARMUP {
			continue;
		}
		if y < -0.1 * peak && !armed {
			armed = true;
			last_negative = None;
		}
		if !armed {
			continue;
		}
		if y < 0.0 {
			if sample < 0.0 {
				last_negative = Some(at);
			}
		} else {
			trigger = Some(match last_negative {
				Some(negative) if sample >= 0.0 => negative + 1,
				_ => at,
			});
			armed = false;
		}
	}
	trigger
}
