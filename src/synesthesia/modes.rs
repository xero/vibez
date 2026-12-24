//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

// The radial mode and the scope's gain are ported from sawari-vis at
// dfce8b5, src/modes.rs and src/dsp.rs. The Lorenz mode is ported from
// cli-visualizer at 5ef9681, src/Transformer/LorenzTransformer.cpp. The
// scope's columns are ported from cava at 73496b1, waveform_envelope of
// waveform.h. All three projects come under the license that follows. The
// other modes are written from the math of the sources their comments name.
//
// Copyright (c) 2026 Mortal
// Copyright (c) 2015 Darby A Payne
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

use std::{collections::VecDeque, f64::consts::PI};

use super::{Look, Mode, Orientation, Sound, analyzer::WINDOW, canvas::Canvas};
use crate::art::{Rgb, Style};

const WHITE: Rgb = [255; 3];

// The correlation meter: in phase, out of phase, and the mark at its
// middle.
const IN_PHASE: Rgb = [0x9e, 0xce, 0x6a];
const OUT_OF_PHASE: Rgb = [0xf7, 0x76, 0x8e];
const MARK: Rgb = [0x56, 0x5f, 0x89];

// cli-visualizer's Lorenz system: the step, the three constants, of which
// the middle one grows with the loudness, and the count its turns wrap at.
const LORENZ_H: f64 = 0.01;
const LORENZ_A: f64 = 10.0;
const LORENZ_B1: f64 = 7.1429;
const LORENZ_B2: f64 = 0.000908845;
const LORENZ_C: f64 = 8.0 / 3.0;
const TURNS: f64 = 1000.0;

// The gradient, from quiet to loud. It holds at least one stop.
struct Tint<'a>(&'a [Rgb]);

impl Tint<'_> {
	// The color at `t`, from 0 at the first stop to 1 at the last, on
	// straight lines between the stops.
	fn at(&self, t: f64) -> Rgb {
		let last = self.0.len() - 1;
		let t = t.clamp(0.0, 1.0) * last as f64;
		let from = (t as usize).min(last.saturating_sub(1));
		mix(self.0[from], self.0[(from + 1).min(last)], t - from as f64)
	}
}

fn mix(a: Rgb, b: Rgb, by: f64) -> Rgb {
	let channel = |a: u8, b: u8| f64::from(a) + (f64::from(b) - f64::from(a)) * by.clamp(0.0, 1.0);
	[0, 1, 2].map(|at| channel(a[at], b[at]).round() as u8)
}

fn dim(color: Rgb, by: f64) -> Rgb {
	color.map(|channel| (f64::from(channel) * by.clamp(0.0, 1.0)).round() as u8)
}

// `count` bars from `bars`: the loudest of each group when there are fewer,
// and the nearest when there are more.
fn pick(bars: &[f64], count: usize) -> Vec<f64> {
	let group = |at: usize| {
		let from = at * bars.len() / count;
		let to = ((at + 1) * bars.len() / count).max(from + 1);
		let group = &bars[from.min(bars.len())..to.min(bars.len())];
		group.iter().copied().fold(0.0, f64::max)
	};
	(0..count).map(group).collect()
}

// The two channels' bars as one set.
fn mono(sound: &Sound) -> Vec<f64> {
	let pairs = sound.left.iter().zip(&sound.right);
	pairs.map(|(left, right)| (left + right) / 2.0).collect()
}

/// Plots `look.mode` from `sound`.
pub(super) fn draw(sound: &Sound, look: &Look, cv: &mut Canvas) {
	if cv.w < 2 || cv.h < 2 || look.gradient.is_empty() {
		return;
	}
	let tint = Tint(look.gradient);
	match look.mode {
		Mode::Bars => bars(sound, &tint, cv),
		Mode::Mirror => mirror(sound, &tint, cv),
		Mode::Scope => scope(sound, &tint, cv),
		Mode::Radial => radial(sound, &tint, cv),
		Mode::Led => led(sound, &tint, cv, look.style),
		Mode::Goniometer => goniometer(sound, &tint, cv, look.orientation),
		Mode::Lorenz => lorenz(sound, &tint, cv),
	}
}

// Where a bar runs: `span` dots from row `from`, a `step` of -1 up or 1
// down.
#[derive(Clone, Copy)]
struct Run {
	from: i64,
	step: i64,
	span: i64,
}

// One bar, a dot wide. A dot's color is sawari's blend: the gradient at
// 0.55 of the dot's height and 0.45 of the bar's value, so a bar at full
// height ends on the last stop. The crest, the bar's last dot, turns toward
// white with the glow of a beat.
fn bar(cv: &mut Canvas, tint: &Tint, x: i64, value: f64, run: Run, glow: f64) {
	let lit = (value * run.span as f64).round() as i64;
	for k in 0..lit.min(run.span) {
		let y = run.from + run.step * k;
		let height = (k + 1) as f64 / run.span as f64;
		let mut color = tint.at(0.55 * height + 0.45 * value);
		if k == lit - 1 {
			color = mix(color, WHITE, glow * 0.7);
			if glow > 0.5 {
				cv.embolden(x, y);
			}
		}
		cv.plot(x, y, color, height as f32);
	}
}

// One dot column of bar and one of gap, in every style.
fn bars(sound: &Sound, tint: &Tint, cv: &mut Canvas) {
	let run = Run {
		from: cv.h - 1,
		step: -1,
		span: cv.h,
	};
	let values = pick(&mono(sound), (cv.w / 2) as usize);
	for (at, value) in values.iter().enumerate() {
		bar(cv, tint, 2 * at as i64, *value, run, sound.glow);
	}
}

// cava's stereo layout: the left channel's bars run from the middle out to
// the left edge and the right channel's out to the right, so the bass sits
// in the middle. Each bar grows up and down from a horizon, as sawari's
// mirror does.
fn mirror(sound: &Sound, tint: &Tint, cv: &mut Canvas) {
	let count = (cv.w / 2).max(2) as usize;
	let half = count / 2;
	let left = pick(&sound.left, half);
	let right = pick(&sound.right, count - half);
	let left = left
		.iter()
		.enumerate()
		.map(|(at, value)| (half - 1 - at, value));
	let right = right
		.iter()
		.enumerate()
		.map(|(at, value)| (half + at, value));
	let horizon = cv.h / 2;
	let up = Run {
		from: horizon - 1,
		step: -1,
		span: horizon,
	};
	let down = Run {
		from: horizon,
		step: 1,
		span: cv.h - horizon,
	};
	for (at, value) in left.chain(right) {
		bar(cv, tint, 2 * at as i64, *value, up, sound.glow);
		bar(cv, tint, 2 * at as i64, *value, down, sound.glow);
	}
}

// Bars cut into segments, after the LED bars of audioMotion-analyzer, from
// their look and none of its code. A lit segment takes the color of its
// zone, and an unlit one shows dim. The three zones take the gradient's
// first stop, its middle, and its last.
fn led(sound: &Sound, tint: &Tint, cv: &mut Canvas, style: Style) {
	// A segment and the gap over it, in dots, and the gap alone. Braille's
	// dots stand apart as they are.
	let (period, gap) = match style {
		Style::Ascii => (3, 1),
		Style::Braille => (1, 0),
		_ => (2, 1),
	};
	let values = pick(&mono(sound), (cv.w / 2) as usize);
	for (at, value) in values.iter().enumerate() {
		let lit = (value * cv.h as f64).round() as i64;
		for k in (0..cv.h).filter(|k| k % period < period - gap) {
			let height = (k + 1) as f64 / cv.h as f64;
			let zone = if height < 0.6 {
				0.0
			} else if height < 0.85 {
				0.5
			} else {
				1.0
			};
			let zone = tint.at(zone);
			let (color, priority) = if k < lit {
				(zone, 1.0)
			} else {
				(dim(zone, 0.22), 0.0)
			};
			cv.plot(2 * at as i64, cv.h - 1 - k, color, priority);
		}
	}
}

/// sawari's scope gain. An envelope follows the peak of the newest
/// samples, up in 50 ms and down in 600, and the gain eases toward the one
/// that puts that peak at 0.85 of full scale.
pub(super) fn gain(peak: f64, envelope: &mut f64, gain: &mut f64, dt: f64) {
	let pace = if peak > *envelope { 0.05 } else { 0.6 };
	*envelope += (peak - *envelope) * (1.0 - (-dt / pace).exp());
	let target = (0.85 / envelope.max(0.0035)).clamp(0.25, 40.0);
	*gain += (target - *gain) * (1.0 - (-dt / 0.25).exp());
}

// The waveform as cava draws it: each dot column spans the lowest to the
// highest of its share of the samples, with one sample more on each side.
// A column also reaches to the one before it, so a steep edge stays joined.
// The height is sawari's, 0.46 of the sheet each way from the middle.
fn scope(sound: &Sound, tint: &Tint, cv: &mut Canvas) {
	let (samples, len) = (&sound.scope, sound.scope.len());
	if len == 0 {
		return;
	}
	let (w, h) = (cv.w as usize, cv.h as f64);
	let scaled = |sample: f32| (f64::from(sample) * sound.gain).clamp(-1.0, 1.0);
	let row = |sample: f32| ((h - 1.0) / 2.0 - scaled(sample) * 0.46 * h).round() as i64;
	let mut last: Option<(i64, i64)> = None;
	for x in 0..w {
		let from = (x * len / w).saturating_sub(1);
		let to = ((x + 1) * len / w + 1).min(len);
		let ends = |(low, high): (f32, f32), sample: &f32| (low.min(*sample), high.max(*sample));
		let (low, high) = samples[from..to].iter().fold((f32::MAX, f32::MIN), ends);
		let (top, bottom) = (row(high), row(low));
		let loud = scaled(low).abs().max(scaled(high).abs());
		let color = dim(tint.at(0.3 + 0.7 * loud), 0.55 + 0.45 * loud);
		let (from, to) = last.map_or((top, bottom), |last| (top.min(last.1), bottom.max(last.0)));
		cv.column(x as i64, from, to, color, loud as f32);
		last = Some((top, bottom));
	}
}

// sawari's radial, in units that keep it round on any cell: the bass at 6
// o'clock, the treble at 12, the same on both sides. A dot lights from the
// inner ring out as far as its bar is loud, and the ring itself shows
// faint. A beat widens the ring and lengthens the bars.
fn radial(sound: &Sound, tint: &Tint, cv: &mut Canvas) {
	let bars = mono(sound);
	let (dw, dh) = cv.dot();
	let (cx, cy) = (cv.w as f64 * dw / 2.0, cv.h as f64 * dh / 2.0);
	let outer = cx.min(cy) - 0.5 * dh.max(dw);
	// A sheet too small for a ring, or a cell shape that is no number.
	if outer.is_nan() || outer <= 0.0 {
		return;
	}
	let inner = outer * 0.24 * (1.0 + 0.35 * sound.glow);
	let span = (outer - inner).max(dh);
	let ring = dim(tint.at(0.22), 0.55);
	let last = bars.len().saturating_sub(1);
	for y in 0..cv.h {
		for x in 0..cv.w {
			let (ox, oy) = ((x as f64 + 0.5) * dw - cx, (y as f64 + 0.5) * dh - cy);
			let r = ox.hypot(oy);
			if r > outer || r < inner - 0.45 * dh {
				continue;
			}
			// The angle from straight down, as a share of a half turn.
			let angle = ox.atan2(oy).abs() / PI;
			let bar = bars.get((angle * last as f64).round() as usize);
			let loud = bar.copied().unwrap_or(0.0);
			let reach = inner + (loud * (1.0 + 0.2 * sound.glow)).min(1.0) * span;
			if loud > 0.012 && r >= inner && r <= reach {
				let out = ((r - inner) / span).clamp(0.0, 1.0);
				let priority = 0.1 + loud + out * 0.05;
				cv.plot(x, y, tint.at(0.55 * out + 0.45 * loud), priority as f32);
			} else if (r - inner).abs() <= 0.42 * dh {
				cv.plot(x, y, ring, -0.5);
			}
		}
	}
}

// Master Pro Audio Analyzer's goniometer: each stereo pair is a dot, right
// minus left across and left plus right up. Mono stands as an upright line,
// wide stereo spreads sideways, and out of phase lies flat. `Horizontal`
// turns the picture a quarter turn to the right, so mono lies flat. The
// bottom row of cells is the correlation meter, a bar from the middle.
fn goniometer(sound: &Sound, tint: &Tint, cv: &mut Canvas, orientation: Orientation) {
	let (dw, dh) = cv.dot();
	let rows = cv.h - cv.sy as i64;
	if rows < 2 {
		return;
	}
	let (cx, cy) = (cv.w as f64 * dw / 2.0, rows as f64 * dh / 2.0);
	let reach = cx.min(cy) * 0.95;
	for (left, right) in sound.pairs.iter().rev().take(WINDOW) {
		let (left, right) = (f64::from(*left), f64::from(*right));
		let side = ((right - left) * 0.5 * sound.gain).clamp(-1.0, 1.0);
		let mid = ((left + right) * 0.5 * sound.gain).clamp(-1.0, 1.0);
		let (x, y) = match orientation {
			Orientation::Vertical => (side, mid),
			Orientation::Horizontal => (mid, -side),
		};
		let far = x.hypot(y).min(1.0);
		let (x, y) = ((cx + x * reach) / dw, (cy - y * reach) / dh);
		cv.plot(x as i64, y as i64, tint.at(0.2 + 0.8 * far), far as f32);
	}

	let middle = cv.w / 2;
	let correlation = sound.correlation.clamp(-1.0, 1.0);
	let end = middle + (correlation * middle as f64).round() as i64;
	let color = if correlation >= 0.0 {
		IN_PHASE
	} else {
		OUT_OF_PHASE
	};
	for y in rows..cv.h {
		for x in middle.min(end)..=middle.max(end) {
			cv.plot(x, y, color, 1.0);
		}
		cv.plot(middle, y, MARK, 2.0);
	}
}

/// How loud the newest twentieth of a second is, for cli-visualizer's
/// Lorenz, and its two turns moved on by `dt` seconds of that loudness. It
/// is the mean size of a sample at 16-bit scale, with the left channel
/// counted twice, as the source has it.
pub(super) fn turn(
	pairs: &VecDeque<(f32, f32)>,
	rate: u32,
	dt: f64,
	turns: &mut (f64, f64),
) -> f64 {
	let count = (rate / 20).max(1) as usize;
	let (mut left, mut right) = (0.0, 0.0);
	for (l, r) in pairs.iter().rev().take(count) {
		left += (f64::from(*l) * 32768.0).abs();
		right += (f64::from(*r) * 32768.0).abs();
	}
	let (left, right) = (left / count as f64 * 2.0, right / count as f64);
	// The source adds the loudness times its frame rate over 65536 on every
	// frame, at 20 frames a second. That is this much a second, which holds
	// the speed at any frame rate.
	let pace = 400.0 / 65536.0 * dt;
	*turns = (
		(turns.0 + left * pace) % TURNS,
		(turns.1 + right * pace) % TURNS,
	);
	(left + right) / 2.0
}

// cli-visualizer's Lorenz: the curve is walked from the same point on every
// frame, one step for each sample of a twentieth of a second. The loudness
// sets its shape, and the two channels turn it about two axes. It is drawn
// in units that keep its shape on any cell, where the source draws in
// cells, and a point's color is how near it is to the nearer of the curve's
// two centers.
fn lorenz(sound: &Sound, tint: &Tint, cv: &mut Canvas) {
	let (dw, dh) = cv.dot();
	let (half_w, half_h) = (cv.w as f64 * dw / 2.0, cv.h as f64 * dh / 2.0);
	let b = LORENZ_B1 + LORENZ_B2 * sound.loudness;
	let center = b - 1.0;
	let equilibria = (LORENZ_C * b - LORENZ_C).max(0.0).sqrt();
	// The curve's bounds, a quarter over so that its body fills the height.
	let bound = LORENZ_C * b * b - (center - b).powi(2) / (b * b);
	let scale = 1.25 * half_h / bound.sqrt();
	let angle = |turns: f64| (turns * 2.0 * PI / TURNS).sin_cos();
	let ((sin_x, cos_x), (sin_y, cos_y)) = (angle(sound.turn.0), angle(sound.turn.1));

	let (mut x, mut y, mut z) = (0.1f64, 0.0f64, 0.0f64);
	let mut furthest = 16.0f64;
	let mut points = Vec::new();
	for step in 0..sound.rate / 20 {
		(x, y, z) = (
			x + LORENZ_H * LORENZ_A * (y - x),
			y + LORENZ_H * (x * (b - z) - y),
			z + LORENZ_H * (x * y - LORENZ_C * z),
		);
		let from = |e: f64| ((x - e).powi(2) + (y - e).powi(2) + (z - center).powi(2)).sqrt();
		let distance = from(equilibria).min(from(-equilibria));
		furthest = furthest.max(distance);
		// The turns are about the curve's own center.
		let deep = z - center;
		let across = (x * cos_y + deep * sin_y) * scale;
		let down = (x * sin_x * sin_y + y * cos_x - deep * cos_y * sin_x) * scale;
		// The first hundred points stick out from the body.
		if step > 100 && across.abs() < half_w && down.abs() < half_h {
			points.push((across, down, distance));
		}
	}
	for (across, down, distance) in points {
		let near = 1.0 - (distance / furthest).min(1.0);
		let (x, y) = ((across + half_w) / dw, (down + half_h) / dh);
		cv.plot(x as i64, y as i64, tint.at(near), near as f32);
	}
}
