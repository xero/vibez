//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

// A port of butterchurn at fbac2f6: the bass, mid, and treble levels of
// src/audio/audioLevels.js, over the equalized magnitudes of
// src/audio/fft.js. They are MilkDrop's levels.
//
// MIT License
//
// Copyright (c) 2013-2018 Jordan Berg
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

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex};

// butterchurn's transform takes 1024 samples and keeps 512 bins.
const SIZE: usize = 1024;
const BINS: usize = SIZE / 2;

// The edges of the bass, mid, and treble bands, in hertz.
const EDGES: [f64; 4] = [20.0, 320.0, 2800.0, 11025.0];

// butterchurn feeds signed 8-bit samples. The long averages start at 1 and
// have a floor, and both are set for that scale.
const SCALE: f64 = 128.0;

/// The loudness of the bass, the mid, and the treble, each against its own
/// long average.
pub(super) struct Levels {
	fft: Arc<dyn Fft<f64>>,
	// The newest mono samples, the oldest first.
	history: Vec<f64>,
	buffer: Vec<Complex<f64>>,
	scratch: Vec<Complex<f64>>,
	equalize: Vec<f64>,
	// The bin each edge falls in.
	bins: [usize; 4],
	long: [f64; 3],
	frame: u32,
}

impl Levels {
	pub fn new(rate: u32) -> Self {
		let fft = FftPlanner::new().plan_fft_forward(SIZE);
		let bucket = f64::from(rate) / SIZE as f64;
		let bin = |hz: f64| ((hz / bucket).round() - 1.0).clamp(0.0, BINS as f64 - 1.0) as usize;
		let equalize = |i: usize| -0.02 * ((BINS - i) as f64 / BINS as f64).ln();
		Self {
			history: vec![0.0; SIZE],
			buffer: vec![Complex::default(); SIZE],
			scratch: vec![Complex::default(); fft.get_inplace_scratch_len()],
			equalize: (0..BINS).map(equalize).collect(),
			bins: EDGES.map(bin),
			long: [1.0; 3],
			frame: 0,
			fft,
		}
	}

	/// Takes the mono samples of one frame, from -1 to 1, and the frame
	/// rate, and gives the bass, mid, and treble levels. A level is its
	/// band's loudness over that band's average of the last few seconds, so
	/// it floats around 1 at any volume. The source keeps a short average
	/// too, for a smoothed level. Nothing here reads one, so it isn't
	/// ported. The samples go in with no window, as the source's do.
	pub fn process(&mut self, samples: &[f64], fps: f64) -> [f64; 3] {
		let new = samples.len().min(SIZE);
		self.history.copy_within(new.., 0);
		self.history[SIZE - new..].copy_from_slice(&samples[samples.len() - new..]);
		for (slot, sample) in self.buffer.iter_mut().zip(&self.history) {
			*slot = Complex::new(sample * SCALE, 0.0);
		}
		self.fft
			.process_with_scratch(&mut self.buffer, &mut self.scratch);

		// The averages are tuned at 30 frames a second, and the power keeps
		// their pace at any other rate.
		let fps = if !fps.is_finite() || fps < 15.0 {
			15.0
		} else {
			fps.min(144.0)
		};
		let keep: f64 = if self.frame < 50 { 0.9 } else { 0.992 };
		let keep = keep.powf(30.0 / fps);
		self.frame = self.frame.saturating_add(1);
		std::array::from_fn(|band| {
			let bins = self.bins[band]..self.bins[band + 1];
			let now: f64 = bins
				.map(|bin| self.equalize[bin] * self.buffer[bin].norm())
				.sum();
			self.long[band] = self.long[band] * keep + now * (1.0 - keep);
			if self.long[band] < 0.001 {
				1.0
			} else {
				now / self.long[band]
			}
		})
	}
}
