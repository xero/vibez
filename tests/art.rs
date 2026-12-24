//  _____      ___ _________  _____      _______
// _\    |____:_   \    __  \/   _//___ \\___   \_
// \     |     /   |    !   /   _)    //    _____/
//  \    :    /    |    |   \   |     |     |    |
//   \       /:    |__  :    \  :     |     :    |
//    \  __// |    /  \      /_       :       ___:
//     \//     \\_/    \____// \\_____X0____//

use std::{collections::HashSet, fs, path::Path};

use vibez::art::{self, Cell, Pixels, Rgb, Style};

const BLACK: Rgb = [0, 0, 0];
const WHITE: Rgb = [255, 255, 255];
const RED: Rgb = [255, 0, 0];
const GREEN: Rgb = [0, 255, 0];
const BLUE: Rgb = [0, 0, 255];

fn pixels(width: usize, height: usize, data: &[Rgb]) -> Pixels {
	Pixels::new(width, height, data.to_vec()).unwrap()
}

fn gray(value: u8) -> Rgb {
	[value; 3]
}

// The mean the engine takes, each channel rounded half up.
fn mean(colors: &[Rgb]) -> Rgb {
	let count = colors.len() as u32;
	let channel = |at: usize| colors.iter().map(|c| u32::from(c[at])).sum::<u32>();
	[0, 1, 2].map(|at| ((channel(at) + count / 2) / count) as u8)
}

#[test]
fn art_engine_resample() {
	// Which sample each pixel of a row lands in. One pixel is lit at a time,
	// and the sample that isn't black is the one whose box holds it.
	let boxes = |width: usize, across: usize| -> Vec<usize> {
		let lit = |x: usize| {
			let row: Vec<Rgb> = (0..width).map(|at| gray(255 * u8::from(at == x))).collect();
			let samples = pixels(width, 1, &row).resample(across, 1);
			assert_eq!(samples.len(), across);
			let on: Vec<usize> = (0..across).filter(|at| samples[*at] != BLACK).collect();
			assert_eq!(on.len(), 1, "{width} to {across}, pixel {x}");
			on[0]
		};
		(0..width).map(lit).collect()
	};
	// The box edges: 3 to 2 is [0,1) and [1,3), and 5 to 2 is [0,2) and [2,5).
	assert_eq!(boxes(3, 2), [0, 1, 1]);
	assert_eq!(boxes(5, 2), [0, 0, 1, 1, 1]);
	// 320 to 107 has a first box of [0,2) and a last box of [317,320).
	let wide = boxes(320, 107);
	assert_eq!(wide[..3], [0, 0, 1]);
	assert_eq!(wide[316..], [105, 106, 106, 106]);

	// The means, half up. The rows `0 1 2 4` and `1 0 3 4` to two samples:
	// the left box sums to 2 over 4 pixels, and the right one to 13.
	let rows = [0, 1, 2, 4, 1, 0, 3, 4].map(gray);
	assert_eq!(pixels(4, 2, &rows).resample(2, 1), [gray(1), gray(3)]);

	// Enlarging reads one pixel for each sample.
	let two = pixels(2, 1, &[RED, BLUE]);
	assert_eq!(
		two.resample(4, 2),
		[RED, RED, BLUE, BLUE, RED, RED, BLUE, BLUE]
	);

	// The longer side is cut to the limit, and the shape stays. A picture
	// that fits is left alone.
	let big = pixels(8, 4, &[RED; 32]);
	let small = big.clone().shrink(4);
	assert_eq!(small, pixels(4, 2, &[RED; 8]));
	assert_eq!(big.clone().shrink(8), big);
	let tall = pixels(1, 9, &[BLUE; 9]).shrink(3);
	assert_eq!((tall.width(), tall.height()), (1, 3));
}

#[test]
fn art_engine_fit() {
	// A square picture in a wide pane, on cells half as wide as tall, is
	// twice as many cells across as down. On square cells it is as many.
	assert_eq!(art::fit(100, 100, 80, 24, 0.5), (48, 24));
	assert_eq!(art::fit(100, 100, 80, 24, 1.0), (24, 24));
	// A wide picture is held by the columns, and a tall one by the rows.
	assert_eq!(art::fit(400, 100, 80, 24, 0.5), (80, 10));
	assert_eq!(art::fit(100, 400, 80, 24, 0.5), (12, 24));
	// The picture is enlarged to fill the pane too.
	assert_eq!(art::fit(2, 2, 80, 24, 0.5), (48, 24));
	// A side never rounds away to nothing.
	assert_eq!(art::fit(1000, 1, 80, 24, 0.5), (80, 1));
	assert_eq!(art::fit(1, 1000, 80, 24, 0.5), (1, 24));
}

#[test]
fn art_engine_glyphs() {
	let at = |code: u32| char::from_u32(code).unwrap();
	assert_eq!(art::quadrant(6), '▞');
	assert_eq!(art::quadrant(9), '▚');
	assert_eq!(art::sextant(1), at(0x1FB00));
	assert_eq!(art::sextant(22), at(0x1FB14));
	assert_eq!(art::sextant(62), at(0x1FB3B));
	assert_eq!(art::octant(0x04), at(0x1CD00));
	assert_eq!(art::octant(0x06), at(0x1CD01));
	assert_eq!(art::octant(0xFE), at(0x1CDE5));
	assert_eq!(art::octant(0xAA), '▐');

	// Every pattern of a set has a glyph of its own, and the empty one is a
	// space in all three.
	let glyphs = |of: fn(u8) -> char, n: u32| -> HashSet<char> {
		(0..1u32 << n).map(|mask| of(mask as u8)).collect()
	};
	let (quadrants, sextants) = (glyphs(art::quadrant, 4), glyphs(art::sextant, 6));
	let octants = glyphs(art::octant, 8);
	assert_eq!(
		(quadrants.len(), sextants.len(), octants.len()),
		(16, 64, 256)
	);
	assert_eq!(
		(art::quadrant(0), art::sextant(0), art::octant(0)),
		(' ', ' ', ' ')
	);
	// The sextant block holds 60 characters and the octant block 230.
	let block = |set: &HashSet<char>, from: u32, to: u32| {
		let inside = set.iter().filter(|c| (from..=to).contains(&u32::from(**c)));
		inside.count()
	};
	assert_eq!(block(&sextants, 0x1FB00, 0x1FB3B), 60);
	assert_eq!(block(&octants, 0x1CD00, 0x1CDE5), 230);

	// Braille, one cell: the top left dot alone, the bottom right dot alone,
	// and the whole right column. A white sample always lights its dot and
	// a black one never does.
	let dots = |lit: &[usize]| {
		let cell: Vec<Rgb> = (0..8)
			.map(|at| gray(255 * u8::from(lit.contains(&at))))
			.collect();
		art::render(&pixels(2, 4, &cell), Style::Braille, 1, 1).cells[0].glyph
	};
	assert_eq!(dots(&[0]), at(0x2801));
	assert_eq!(dots(&[7]), at(0x2880));
	assert_eq!(dots(&[1, 3, 5, 7]), at(0x28B8));
}

#[test]
fn art_engine_half() {
	// Red and green over blue and white. Each cell is the lower half block,
	// with the upper sample behind it and the lower one in it.
	let grid = art::render(&pixels(2, 2, &[RED, GREEN, BLUE, WHITE]), Style::Half, 2, 1);
	let cell = |bg, fg| Cell {
		glyph: '▄',
		fg: Some(fg),
		bg: Some(bg),
	};
	assert_eq!(grid.cells, [cell(RED, BLUE), cell(GREEN, WHITE)]);

	// Two equal samples are a space on that color.
	let grid = art::render(&pixels(1, 2, &[RED, RED]), Style::Half, 1, 1);
	let flat = Cell {
		glyph: ' ',
		fg: None,
		bg: Some(RED),
	};
	assert_eq!(grid.cells, [flat]);
}

#[test]
fn art_engine_xterm() {
	for (color, entry) in [
		(BLACK, 16),
		(WHITE, 231),
		(RED, 196),
		([128, 128, 128], 244),
		([18, 18, 18], 233),
		([95, 135, 175], 67),
		([100, 150, 200], 68),
	] {
		assert_eq!(art::xterm(color), entry, "{color:?}");
	}
}

#[test]
fn art_engine_fills() {
	// A picture with no two pixels alike, drawn smaller, larger, and at odd
	// shapes. The grid is as many cells as were asked for, whatever the
	// picture's own size.
	let data: Vec<Rgb> = (0..35u8).map(|at| [at * 7, 255 - at * 7, at]).collect();
	let src = pixels(7, 5, &data);
	for style in Style::ALL {
		for (cols, rows) in [(1, 1), (3, 2), (2, 9), (7, 5), (80, 24), (33, 1)] {
			let grid = art::render(&src, style, cols, rows);
			assert_eq!((grid.cols, grid.rows), (cols, rows), "{style:?}");
			assert_eq!(grid.cells.len(), cols * rows, "{style:?} {cols}x{rows}");
		}
	}
}

fn fixture(name: &str) -> Vec<u8> {
	let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/art");
	fs::read(dir.join(name)).unwrap()
}

#[test]
fn art_decode_png() {
	// Three pixels by two, with 8 bits to a channel and no alpha.
	let rgb = art::decode(&fixture("rgb.png")).unwrap();
	let rows = [RED, GREEN, BLUE, [10, 20, 30], [128, 128, 128], WHITE];
	assert_eq!(rgb, pixels(3, 2, &rows));

	// Four pixels with alpha 255, 128, 0, and 64, drawn over black. Each
	// channel keeps the share its alpha gives it, to the nearest whole.
	let over = |[r, g, b]: Rgb, alpha: u8| {
		[r, g, b].map(|c| (f64::from(c) * f64::from(alpha) / 255.0).round() as u8)
	};
	let rows = [
		over(RED, 255),
		over(GREEN, 128),
		over(BLUE, 0),
		over([200, 100, 50], 64),
	];
	assert_eq!(rows, [RED, [0, 128, 0], BLACK, [50, 25, 13]]);
	assert_eq!(
		art::decode(&fixture("rgba.png")).unwrap(),
		pixels(2, 2, &rows)
	);

	// A palette of four colors at two bits to a pixel.
	let palette = art::decode(&fixture("palette.png")).unwrap();
	assert_eq!(palette, pixels(2, 2, &[BLACK, WHITE, RED, BLUE]));
}

#[test]
fn art_decode_jpeg() {
	// Each file is 16 by 16 pixels of one color. JPEG loses a little, so a
	// channel may be off by 3.
	for (name, color) in [
		("baseline.jpg", [200, 100, 50]),
		("progressive.jpg", [30, 160, 220]),
	] {
		let picture = art::decode(&fixture(name)).unwrap();
		assert_eq!((picture.width(), picture.height()), (16, 16), "{name}");
		// A picture's samples at its own size are its pixels.
		for pixel in picture.resample(16, 16) {
			let near = pixel.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 3);
			assert!(near, "{name}: {pixel:?}");
		}
	}
}

#[test]
fn art_decode_refuses() {
	// Bytes that are neither format, and a file of each format that is cut
	// short or holds nothing after its first bytes. Each one is an error.
	let (png, jpeg) = (fixture("rgb.png"), fixture("baseline.jpg"));
	for bytes in [
		&b""[..],
		b"GIF89a",
		b"\x89PNG stand-in",
		b"\x89PNG\r\n\x1a\n",
		b"\x89PNG\r\n\x1a\nnot a chunk at all",
		b"\xff\xd8",
		b"\xff\xd8\xff\xe0 not a segment",
		&png[..png.len() / 2],
		&jpeg[..jpeg.len() / 2],
		&[0; 64],
		&[0xff; 64],
	] {
		assert!(art::decode(bytes).is_err(), "{bytes:?}");
	}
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

// PNG Specification §5.3, Chunk layout. A chunk is the length of its data,
// its type, the data, and a CRC of the type and the data.
fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
	let checked = [&kind[..], data].concat();
	let length = u32::try_from(data.len()).unwrap().to_be_bytes();
	[&length[..], &checked, &crc(&checked).to_be_bytes()].concat()
}

// PNG Specification §5.2, PNG signature, and §11.2.1, IHDR Image header. The
// header is the width, the height, 8 bits to a sample, color type 0 for
// gray, and three zeros for the compression, the filter, and no interlace.
fn png_header(width: u32, height: u32) -> Vec<u8> {
	let size = [width.to_be_bytes(), height.to_be_bytes()].concat();
	let header = chunk(b"IHDR", &[&size[..], &[8, 0, 0, 0, 0]].concat());
	[&b"\x89PNG\r\n\x1a\n"[..], &header].concat()
}

/// A whole PNG of black pixels, built here byte by byte.
fn black_png(width: u32, height: u32) -> Vec<u8> {
	// PNG Specification §9.2, Filter types for filter method 0. A row starts
	// with its filter type, and 0 leaves the row as it is.
	let lines = vec![0u8; (1 + width as usize) * height as usize];
	// RFC 1950 §2.2, Data format. Two header bytes that are a multiple of
	// 31 as one number, the deflate data, and an Adler-32 of the lines.
	let (mut low, mut high) = (1u32, 0u32);
	for byte in &lines {
		low = (low + u32::from(*byte)) % 65521;
		high = (high + low) % 65521;
	}
	// RFC 1951 §3.2.4, Non-compressed blocks. One last block, stored: its
	// length and the complement of that, low byte first, and the bytes.
	let length = u16::try_from(lines.len()).unwrap();
	let data = [
		&[0x78, 0x01, 0x01][..],
		&length.to_le_bytes(),
		&(!length).to_le_bytes(),
		&lines,
		&(high << 16 | low).to_be_bytes(),
	]
	.concat();
	[
		png_header(width, height),
		chunk(b"IDAT", &data),
		chunk(b"IEND", &[]),
	]
	.concat()
}

// ITU-T T.81 §B.2.2, Frame header syntax. After the marker come the header's
// length in two bytes, the sample precision in one, and then the number of
// lines and the number of samples to a line, two bytes each.
fn jpeg_sized(name: &str, width: u16, height: u16) -> Vec<u8> {
	let mut bytes = fixture(name);
	// ITU-T T.81 §B.1.1.3, Marker assignments. A baseline frame starts with
	// `FFC0` and a progressive one with `FFC2`.
	let frame = |pair: &[u8]| pair == [0xff, 0xc0] || pair == [0xff, 0xc2];
	let at = bytes.windows(2).position(frame).unwrap();
	bytes[at + 5..at + 7].copy_from_slice(&height.to_be_bytes());
	bytes[at + 7..at + 9].copy_from_slice(&width.to_be_bytes());
	bytes
}

#[test]
fn art_decode_cap() {
	let size = |bytes: &[u8]| art::decode(bytes).map(|picture| (picture.width(), picture.height()));

	// A whole PNG of 4096 pixels on a side decodes, and one pixel more on
	// either side is refused.
	assert_eq!(size(&black_png(4096, 1)).unwrap(), (4096, 1));
	assert_eq!(size(&black_png(1, 4096)).unwrap(), (1, 4096));
	assert!(size(&black_png(4097, 1)).is_err());
	assert!(size(&black_png(1, 4097)).is_err());

	// The fixtures with another size written into the frame header. The
	// decoder fills the pixels the file lacks, so it is the size alone that
	// refuses a picture here.
	for name in ["baseline.jpg", "progressive.jpg"] {
		assert_eq!(
			size(&jpeg_sized(name, 4096, 16)).unwrap(),
			(4096, 16),
			"{name}"
		);
		assert_eq!(
			size(&jpeg_sized(name, 16, 4096)).unwrap(),
			(16, 4096),
			"{name}"
		);
		assert!(size(&jpeg_sized(name, 4097, 16)).is_err(), "{name}");
		assert!(size(&jpeg_sized(name, 16, 4097)).is_err(), "{name}");
		assert!(size(&jpeg_sized(name, 65535, 65535)).is_err(), "{name}");
	}

	// A header that claims the largest size its format can write, with no
	// pixels behind it. PNG Specification §11.2.1 holds a side to 31 bits,
	// and the frame header of a JPEG to 16. The PNG is refused for its size
	// and not for what it lacks, because a header of a size the cap allows
	// fails with another reason.
	let huge = art::decode(&png_header(0x7fff_ffff, 0x7fff_ffff)).unwrap_err();
	let cut = art::decode(&png_header(16, 16)).unwrap_err();
	assert_ne!(huge.to_string(), cut.to_string());
	assert!(huge.to_string().contains("4096"), "{huge}");
	let frame = b"\xff\xd8\xff\xc0\x00\x0b\x08\xff\xff\xff\xff\x01\x01\x11\x00";
	assert!(art::decode(frame).is_err());
}

// Draws one cell from the samples of that cell.
fn cell(style: Style, across: usize, samples: &[Rgb]) -> Cell {
	let src = pixels(across, samples.len() / across, samples);
	art::render(&src, style, 1, 1).cells[0]
}

#[test]
fn art_partition() {
	// Two colors that are far apart, laid out in every pattern a cell of the
	// set can hold. The glyph and its colors may be the pattern's or its
	// opposite's, so the check is on what the cell paints: each part of the
	// glyph that is filled paints the foreground, and the rest paints the
	// background.
	let (on, off) = ([250, 200, 10], [20, 30, 120]);
	for (style, glyph, n) in [
		(Style::Quadrant, art::quadrant as fn(u8) -> char, 4),
		(Style::Sextant, art::sextant, 6),
		(Style::Octant, art::octant, 8),
	] {
		for pattern in 0..1u32 << n {
			let samples: Vec<Rgb> = (0..n)
				.map(|at| if (pattern >> at) & 1 == 1 { on } else { off })
				.collect();
			let drawn = cell(style, 2, &samples);
			let filled = (0..1u32 << n).find(|mask| glyph(*mask as u8) == drawn.glyph);
			let filled = filled.unwrap_or_else(|| panic!("{style:?} {pattern}: no such glyph"));
			let painted: Vec<Option<Rgb>> = (0..n)
				.map(|at| {
					if (filled >> at) & 1 == 1 {
						drawn.fg
					} else {
						drawn.bg
					}
				})
				.collect();
			let wanted: Vec<Option<Rgb>> = samples.iter().copied().map(Some).collect();
			assert_eq!(painted, wanted, "{style:?} {pattern}");
		}
	}
}

// How many dots a braille glyph lights.
fn dots(glyph: char) -> u32 {
	let pattern = u32::from(glyph).checked_sub(0x2800).unwrap();
	assert!(pattern < 256, "{glyph:?} is no braille pattern");
	pattern.count_ones()
}

#[test]
fn art_braille() {
	// Four cells by two are 8 samples by 8, one tile of the threshold map.
	// A tile of one gray lights a dot for each threshold the gray passes,
	// and the map holds each of 0 to 63 once. A sample passes threshold `m`
	// when its gray over 255 is more than `m` and a half over 64.
	let blank = char::from_u32(0x2800).unwrap();
	for level in 0..=255u8 {
		let grid = art::render(&pixels(8, 8, &[gray(level); 64]), Style::Braille, 4, 2);
		let lit: u32 = grid.cells.iter().map(|cell| dots(cell.glyph)).sum();
		let passes = |m: &u32| f64::from(level) / 255.0 > (f64::from(*m) + 0.5) / 64.0;
		assert_eq!(lit, (0..64).filter(passes).count() as u32, "gray {level}");
		for cell in grid.cells {
			// The dots take the gray, and a cell with no dot has no color. No
			// cell has a background.
			let fg = (cell.glyph != blank).then_some(gray(level));
			assert_eq!((cell.fg, cell.bg), (fg, None), "gray {level}");
		}
	}

	// White lights every dot and black lights none.
	let full = char::from_u32(0x28FF).unwrap();
	let all = |color: Rgb| art::render(&pixels(8, 8, &[color; 64]), Style::Braille, 4, 2);
	assert!(all(WHITE).cells.iter().all(|cell| cell.glyph == full));
	assert!(all(BLACK).cells.iter().all(|cell| cell.glyph == blank));

	// The map's lowest threshold is at its top left, and its next is four
	// samples across and four down. So the darkest gray that lights a dot
	// lights the first cell's top left one, and the next step up adds the
	// top left dot of the third cell in the second row.
	let first = char::from_u32(0x2801).unwrap();
	let glyphs = |level: u8| -> Vec<char> {
		let grid = art::render(&pixels(8, 8, &[gray(level); 64]), Style::Braille, 4, 2);
		grid.cells.iter().map(|cell| cell.glyph).collect()
	};
	let mut one = [blank; 8];
	one[0] = first;
	assert_eq!(glyphs(2), one);
	let mut two = one;
	two[6] = first;
	assert_eq!(glyphs(6), two);

	// The dots take the mean color of the samples that lit them. These four
	// colors are bright enough for any threshold, and black lights nothing.
	let bright = [WHITE, [255, 250, 240], [250, 255, 245], [245, 250, 255]];
	let samples = [
		bright[0], BLACK, BLACK, bright[1], bright[2], BLACK, BLACK, bright[3],
	];
	let drawn = cell(Style::Braille, 2, &samples);
	// Dots 1, 5, 3, and 8, which are bits 0, 4, 2, and 7.
	assert_eq!(drawn.glyph, char::from_u32(0x2800 + 0b1001_0101).unwrap());
	assert_eq!((drawn.fg, drawn.bg), (Some(mean(&bright)), None));
}

#[test]
fn art_ascii() {
	// The ramp, from the most ink to the least.
	const RAMP: &str = "@#$%&8BMW*mwqpdbkhaoQ0OZXYUJCLtfjzxnuvcr[]{}1()|/?Il!i><+_~-;,. ";
	assert_eq!(RAMP.len(), 64);
	// The glyph for a color: its gray in whole numbers, turned over so that
	// a bright color takes a heavy glyph, and then its place on the ramp.
	let glyph = |[r, g, b]: Rgb| {
		let gray = (77 * u32::from(r) + 151 * u32::from(g) + 28 * u32::from(b)) >> 8;
		let index = (255 - gray) as usize * RAMP.len() / 256;
		char::from(RAMP.as_bytes()[index])
	};
	// White lands on the heavy end and black on the space.
	assert_eq!((glyph(WHITE), glyph(BLACK)), ('@', ' '));
	let mut seen = HashSet::new();
	for color in [
		BLACK,
		WHITE,
		RED,
		GREEN,
		BLUE,
		[128, 128, 128],
		[64, 64, 64],
		[180, 180, 180],
		[100, 150, 200],
		[40, 40, 40],
		[200, 200, 200],
		[3, 4, 5],
		[252, 251, 250],
	] {
		let drawn = cell(Style::Ascii, 1, &[color]);
		assert_eq!(drawn.glyph, glyph(color), "{color:?}");
		// The glyph is in the sample's own color, on no background.
		assert_eq!((drawn.fg, drawn.bg), (Some(color), None), "{color:?}");
		seen.insert(drawn.glyph);
	}
	// The colors above spread over the ramp and don't all land on one end.
	assert!(seen.len() >= 10, "{seen:?}");
}
