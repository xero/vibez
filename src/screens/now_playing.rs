//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use crossterm::event::KeyEvent;
use ratatui::{
	buffer::Buffer,
	layout::Rect,
	style::Style,
	text::{Line, Span},
	widgets::Widget,
};

use crate::{
	app::{Action, Shared},
	config::Settings,
	model::Track,
	player,
};

/// One pane's cursor and scroll on this screen. It has nothing to keep yet.
#[derive(Default)]
pub struct State;

pub fn key(_state: &mut State, _shared: &Shared, _key: KeyEvent) -> Vec<Action> {
	Vec::new()
}

/// xero's mockup: the artist and the title, the playhead, and the media
/// buttons. With no track there is only the first line, which names the
/// screen. With no sound device the first line starts with the marker.
pub fn draw(_state: &State, shared: &Shared, cfg: &Settings, area: Rect, buf: &mut Buffer) {
	let room = usize::from(area.width);
	let mut first = match &shared.track {
		Some(track) => names(track, cfg),
		None => Line::from("now playing"),
	};
	// The marker is plain text. An empty one takes no cell, so it gets no
	// space after it either.
	let marker = &cfg.symbols.silent;
	if shared.silent && !marker.is_empty() {
		first.spans.insert(0, Span::raw(format!("{marker} ")));
	}
	let mut lines = vec![first];
	if let Some(track) = &shared.track {
		lines.push(playhead(shared, track, cfg, room).into());
		lines.push(buttons(shared, cfg, room).into());
	}
	// A pane too short for every line shows the ones that fit, from the top.
	for (line, row) in lines.into_iter().zip(area.rows()) {
		line.render(row, buf);
	}
}

fn width(text: &str) -> usize {
	Span::raw(text).width()
}

fn names<'a>(track: &'a Track, cfg: &Settings) -> Line<'a> {
	let title = Span::styled(track.title.as_str(), Style::new().fg(cfg.colors.title));
	match &track.artist {
		Some(artist) => Line::from(vec![
			Span::styled(artist.as_str(), Style::new().fg(cfg.colors.artist)),
			Span::raw(" "),
			title,
		]),
		None => Line::from(title),
	}
}

// The rewind glyph, the playhead on its line, and the fast-forward glyph.
// The head sits on the line's first cell at the start of the track and on
// its last cell at the end. This line is the track length display.
fn playhead(shared: &Shared, track: &Track, cfg: &Settings, room: usize) -> String {
	let sym = &cfg.symbols;
	let ends = width(&sym.rewind) + width(&sym.forward) + 2;
	let cells = room.saturating_sub(ends) / width(&sym.track).max(1);
	let played = match track.length.as_secs_f64() {
		0.0 => 0.0,
		length => (shared.position.as_secs_f64() / length).min(1.0),
	};
	let head = (played * cells.saturating_sub(1) as f64).round() as usize;
	let line: String = (0..cells)
		.map(|cell| if cell == head { &sym.head } else { &sym.track }.as_str())
		.collect();
	format!("{} {line} {}", sym.rewind, sym.forward)
}

// Previous, play or pause, stop, and next, spread across the pane. The
// second one shows what its key does next, so it is the pause glyph while a
// track plays.
fn buttons(shared: &Shared, cfg: &Settings, room: usize) -> String {
	let sym = &cfg.symbols;
	let toggle = match shared.state {
		player::State::Playing => &sym.pause,
		_ => &sym.play,
	};
	// Play and pause share a slot as wide as the wider of them, so stop and
	// next stay put when one replaces the other.
	let slot = width(&sym.play).max(width(&sym.pause));
	let toggle = format!("{toggle}{}", " ".repeat(slot - width(toggle)));
	let glyphs = [&sym.previous, &toggle, &sym.stop, &sym.next];
	let spare = room.saturating_sub(glyphs.iter().map(|glyph| width(glyph)).sum());
	let mut line = String::new();
	let mut spent = 0;
	for (i, glyph) in glyphs.into_iter().enumerate() {
		// The spare cells go to the three gaps as evenly as they divide.
		let upto = spare * i / 3;
		line.push_str(&" ".repeat(upto - spent));
		line.push_str(glyph);
		spent = upto;
	}
	line
}
