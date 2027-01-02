//! Every program in `examples/ghoul`, one game per machine, run in necro-vm: its picture after some frames
//! is pinned, and it takes its player's input. The pictures were looked at on 2026-12-30
//! (`NECRO_DUMP_FRAMES=1` writes them to `target/ghoul-frames`), against each header comment:
//! - bricks.nes: four pairs of rows of bricks in red, orange, green and blue, a blue one gone, the ball
//!   leaving at the bottom right and the white bat in the middle (the test's own PPM is grey);
//! - stars.genesis: five yellow stars on dark blue, 0000 at the top left, the basket on the grass;
//! - hurdles.c64: the yellow runner on green ground in front of a hurdle, SCORE 000 above;
//! - rocks.atari2600: the grey rock at the left above the yellow ship, on 192 blue lines;
//! - snake.apple2: the white snake with its inverse O for a head, a star, SCORE 0000 at the bottom;
//! - lander.amiga: the white ship on a sky from black to blue, over brown land with its pad;
//! - rings.psx (2027-01-01): gold rings of eight sides, each lighter than the one behind it, over a sky from
//!   dark blue to purple with stars, the white ship in the middle, 000 and three white squares above;
//! - bomberpunk.gameboy (2027-01-02, in MAME's Game Boy Color: the title, rounds of the player and of bots, the falling
//!   blocks, both arenas and a won match; and on its Game Boy the words that it needs a Color): the title with the four
//!   characters; then the rooftop's blocks, with a character in each corner, their heads and wins above with the time
//!   between them, and ROUND 1. What it puts in video memory is pinned;
//! - bomberpunk.neogeo (2027-01-01; MAME's picture, VRAM and instructions agree, in the title and in a round): the
//!   logo from cyan to magenta and the four characters in the alley; then the blocks of the rooftop, with a
//!   character in each corner, their heads and wins above with 2:00 between them, and GO!;
//! - bomberpunk.psx (2027-01-01; the same in MAME, where rounds, both arenas and a won match were looked at too): the
//!   title with the four characters standing in the darkened alley; then the rooftop with the same things as the Neo
//!   Geo's, in cells of 22 pixels;
//! - bomberpunk.snes (2027-01-01, in MAME: the title, rounds of one and two players and of bots, the falling
//!   blocks, both arenas and a won match): the same, in cells of 16 pixels. What it puts in video memory is pinned;
//! - caves.snes (2027-01-01, in MAME, as necro-vm has only its CPU): the blue ship in a brown cave with lighter
//!   edges, grey stars on dark blue behind it, 0000 at the top right. What it puts in video memory is pinned.

#[path = "../../necro-vm/tests/common/amiga.rs"]
mod boot;
mod common;
#[path = "common/snes.rs"]
mod console;
#[path = "common/gameboy.rs"]
mod handheld;

use common::*;
use necro_vm::amiga::timing::{FRAME_H, FRAME_W, TICKS_PER_FRAME};
use necro_vm::amiga::Amiga;
use necro_vm::apple2::Apple2;
use necro_vm::atari2600::{timing::LINES_NTSC, Atari2600};
use necro_vm::c64::timing::{VISIBLE_HEIGHT, VISIBLE_WIDTH};
use necro_vm::c64::{Roms, C64};
use necro_vm::genesis::Genesis;
use necro_vm::neogeo::{lspc::render, timing, NeoGeo, Options, Roms as NeoRoms};
use necro_vm::nes::Nes;
use necro_vm::psx::Psx;
use necro_vm::{fnv64, Machine, Trace, FNV_START};
use necroassembler::Output;

const GAMES: [&str; 12] = [
    "bomberpunk.gameboy",
    "bomberpunk.neogeo",
    "bomberpunk.psx",
    "bomberpunk.snes",
    "bricks.nes",
    "caves.snes",
    "hurdles.c64",
    "lander.amiga",
    "rings.psx",
    "rocks.atari2600",
    "snake.apple2",
    "stars.genesis",
];

/// Builds an example for the machine its name ends in; none has a warning.
fn game(name: &str) -> Output {
    build_file(&repo("examples/ghoul").join(format!("{name}.ghoul")), name.rsplit('.').next().unwrap())
}

/// Runs a machine until it has shown `frames` frames.
fn run<M: Machine>(m: &mut M, frames: u64, count: impl Fn(&M) -> u64) {
    let mut t = Trace::default();
    while count(m) < frames {
        m.tick(&mut t);
        assert!(m.take_stop().is_none() && m.halted().is_none(), "stopped at cycle {}", m.cycle());
    }
}

/// The address of a variable.
fn at(o: &Output, name: &str) -> u16 {
    o.symbols.iter().find(|s| s.0 == name).unwrap_or_else(|| panic!("no '{name}'")).1 as u16
}

#[test]
fn each_example_is_tested() {
    let mut names: Vec<String> = std::fs::read_dir(repo("examples/ghoul"))
        .unwrap()
        .filter_map(|e| Some(e.ok()?.file_name().into_string().ok()?.strip_suffix(".ghoul")?.to_string()))
        .collect();
    names.sort();
    assert_eq!(names, GAMES);
}

#[test]
fn bricks() {
    let o = game("bricks.nes");
    let mut m = Nes::new(&o.bytes).unwrap();
    let (bat, left) = (at(&o, "bat"), at(&o, "left"));
    let frame = |m: &Nes| m.bus.ppu.frame_count;
    run(&mut m, 130, frame);
    let fb = m.bus.ppu.frame.bytes();
    let rgb: Vec<u8> = fb.chunks(2).flat_map(|c| [c[0] * 4; 3]).collect();
    dump("bricks", 256, 240, &rgb);
    assert_eq!(fnv64(FNV_START, fb), 18766924191368328);
    assert_eq!((m.peek(bat), m.peek(left)), (112, 111));
    m.input(0, 0x40); // left
    run(&mut m, 150, frame);
    assert!(m.peek(bat) < 60);
    m.input(0, 0x80);
    run(&mut m, 250, frame);
    assert_eq!(m.peek(bat), 214, "right, as far as it goes");
}

#[test]
fn stars() {
    let o = game("stars.genesis");
    let mut m = Genesis::new(&o.bytes).unwrap();
    let basket = o.symbols.iter().find(|s| s.0 == "basket").unwrap().1 as usize & 0xFFFF;
    let x = |m: &Genesis| u16::from_be_bytes([m.sys.ram.read8(basket), m.sys.ram.read8(basket + 1)]);
    let frame = |m: &Genesis| m.sys.vdp.frame as u64;
    run(&mut m, 130, frame);
    let fb = m.sys.vdp.frame_buffer.bytes();
    let level = |w: &[u8], n: u32| (u16::from_be_bytes([w[0], w[1]]) >> n & 7) as u8 * 36;
    let rgb: Vec<u8> = fb.chunks(2).flat_map(|w| [level(w, 0), level(w, 3), level(w, 6)]).collect();
    dump("stars", 320, 240, &rgb);
    assert_eq!(fnv64(FNV_START, fb), 12980861014183100320);
    assert_eq!(x(&m), 152);
    m.input(0, 0x04); // left
    run(&mut m, 180, frame);
    assert_eq!(x(&m), 0);
    m.input(0, 0x08);
    run(&mut m, 270, frame);
    assert_eq!(x(&m), 304);
}

#[test]
fn hurdles() {
    let o = game("hurdles.c64");
    let mut m = C64::new(&o.bytes, Roms::default()).unwrap();
    let (height, score) = (at(&o, "height"), at(&o, "score"));
    let frame = |m: &C64| m.bus.vic.frame_count;
    run(&mut m, 118, frame);
    let rgb = m.picture();
    dump("hurdles", VISIBLE_WIDTH, VISIBLE_HEIGHT, &rgb);
    assert_eq!(fnv64(FNV_START, &rgb), 14716783497912696024);
    assert_eq!(m.peek(height), 0);
    m.input(0, 0x10); // fire
    run(&mut m, 122, frame);
    m.input(0, 0);
    run(&mut m, 136, frame);
    assert!(m.peek(height) > 40);
    run(&mut m, 200, frame);
    assert_eq!((m.peek(height), m.peek(score)), (0, 1), "over the first");
    run(&mut m, 400, frame);
    assert_eq!(m.peek(score), 0, "and into the second");
}

/// Every frame has the 262 lines a television expects, whatever the game does in it.
#[test]
fn rocks() {
    let o = game("rocks.atari2600");
    let mut m = Atari2600::new(&o.bytes).unwrap();
    let (ship, flash) = (at(&o, "ship_x"), at(&o, "flash"));
    let frame = |m: &Atari2600| m.bus.tia.frame_count;
    let mut end = 0;
    let mut to = |m: &mut Atari2600, frames: u64, each: &mut dyn FnMut(&Atari2600)| {
        while frame(m) < frames {
            let n = frame(m);
            run(m, n + 1, frame);
            if n > 1 {
                assert_eq!(m.cycle() / 76 - end, LINES_NTSC, "frame {n}");
            }
            end = m.cycle() / 76;
            each(m);
        }
    };
    to(&mut m, 40, &mut |_| ());
    let fb = m.bus.tia.frame.bytes();
    dump("rocks", 160, fb.len() / 160, &fb.iter().flat_map(|&c| [c; 3]).collect::<Vec<_>>());
    assert_eq!(fnv64(FNV_START, fb), 18227297520440951765);
    assert_eq!(m.peek(ship), 76);
    m.input(0, 0x04); // left, under the first rock
    to(&mut m, 58, &mut |_| ());
    m.input(0, 0);
    let mut hits = 0;
    to(&mut m, 200, &mut |m| hits += (m.peek(flash) == 29) as u32);
    assert_eq!(hits, 1);
    m.input(0, 0x08);
    to(&mut m, 400, &mut |_| ());
    assert_eq!(m.peek(ship), 150);
}

#[test]
fn snake() {
    let o = game("snake.apple2");
    let mut m = Apple2::new(&o.bytes, None, None).unwrap();
    let down = at(&o, "down");
    let frame = |m: &Apple2| m.bus.video.frame_count;
    run(&mut m, 60, frame);
    let rgb = m.picture();
    dump("snake", 560, 192, &rgb);
    assert_eq!(fnv64(FNV_START, &rgb), 2130436177235139133);
    assert_eq!(m.peek(down), 0);
    m.input(0, 'I' as u32);
    run(&mut m, 70, frame);
    assert_eq!(m.peek(down), 0xFF, "up");
    m.input(0, 'M' as u32);
    run(&mut m, 80, frame);
    assert_eq!(m.peek(down), 0xFF, "it can't turn back on itself");
}

#[test]
fn lander() {
    let o = game("lander.amiga");
    // the colour the land has, which says how the landing went, after holding `stick` for some frames
    let play = |moves: &[(u32, u64)]| {
        let mut m = Amiga::new(&boot::boot_rom(&o.bytes)).unwrap();
        let mut t = Trace::default();
        for &(stick, frames) in moves {
            m.input(1, stick);
            for _ in 0..frames * TICKS_PER_FRAME {
                m.tick(&mut t);
                assert!(m.halted().is_none(), "{:?}", m.halted());
                assert!(m.sys.happened.unmapped.is_none(), "{:?}", m.sys.happened.unmapped);
            }
        }
        m
    };
    let land = |m: &Amiga| {
        let at = ((270 - 0x1A) * 2 * FRAME_W + 600) * 2;
        let fb = m.sys.denise.frame.bytes();
        u16::from_le_bytes([fb[at], fb[at + 1]]) & 0xFFF
    };
    let m = play(&[(0, 60)]);
    let fb = m.sys.denise.frame.bytes();
    let rgb: Vec<u8> = fb.chunks(2).flat_map(|c| [(c[1] & 15) * 17, (c[0] >> 4) * 17, (c[0] & 15) * 17]).collect();
    dump("lander", FRAME_W, FRAME_H, &rgb);
    assert_eq!(fnv64(FNV_START, fb), 7485945456702428293);
    assert_eq!(land(&m), 0x864);
    assert_eq!(land(&play(&[(0, 120)])), 0xC22, "with no engine it comes down hard");
    // a short fall, then the engine every third frame: that keeps the speed
    let gently: Vec<(u32, u64)> = [(0, 14)].into_iter().chain([(0, 2), (1, 1)].repeat(78)).collect();
    assert_eq!(land(&play(&gently)), 0x4C4, "down on the pad");
}

/// Steering towards the nearest ring scores, and steering away loses a life.
#[test]
fn rings() {
    let o = game("rings.psx");
    let at = |name: &str| o.symbols.iter().find(|s| s.0 == name).unwrap().1 as usize & 0x1F_FFFF;
    let word = |m: &Psx, name: &str| m.sys.ram.read32(at(name));
    let to = |m: &mut Psx, frames: u32| {
        let mut t = Trace::default();
        while m.cycle() < 1000 || word(m, "frames") < frames {
            m.tick(&mut t);
            assert!(m.take_stop().is_none() && m.halted().is_none(), "{:?}", m.halted());
        }
    };
    let mut m = Psx::new(&o.bytes, None).unwrap();
    to(&mut m, 40);
    let rgb = psx_picture(&m);
    dump("rings", 320, 240, &rgb);
    assert_eq!(fnv64(FNV_START, &rgb), 13366394792416492409);
    // the nearest ring's place less the ship's
    let off = |m: &Psx, n: usize, ship: &str| {
        m.sys.ram.read32(at("rings") + word(m, "first") as usize * 12 + n * 4) as i32 - word(m, ship) as i32
    };
    for frame in 41..130 {
        let (x, y) = (off(&m, 0, "ship_x"), off(&m, 1, "ship_y"));
        let held = |on: bool, button: u32| if on { button } else { 0 };
        m.input(0, held(x > 2, 0x20) | held(x < -2, 0x80) | held(y > 2, 0x40) | held(y < -2, 0x10));
        to(&mut m, frame);
    }
    assert_eq!((word(&m, "score"), word(&m, "lives")), (2, 3));
    m.sys.ram.write32(at("lives"), 1);
    let mut frame = 130;
    while word(&m, "lives") > 0 {
        m.input(0, if off(&m, 0, "ship_x") > 0 { 0x80 } else { 0x20 }); // away from it
        to(&mut m, frame);
        frame += 1;
        assert!(frame < 250, "it scores anyway");
    }
    m.input(0, 8); // Start
    to(&mut m, frame + 4);
    assert_eq!(word(&m, "lives"), 3);
}

/// Keeping the ship in the middle of the cave gets it far, and letting it fall ends the game.
#[test]
fn caves() {
    let o = game("caves.snes");
    let at = |name: &str| o.symbols.iter().find(|s| s.0 == name).unwrap().1 as u32;
    let mut m = console::Snes::new(&o.bytes);
    m.run(40);
    let maps = fnv64(FNV_START, &m.board.vram[0x800..0x2000]);
    assert_eq!((maps, m.board.sprites[2], m.board.reg(0x2100)), (4218741869408066582, 10, 15));
    // the rows of rock above the way where the ship is going to be
    let way = |m: &console::Snes, ahead: u32| {
        let column = (m.word(at("scroll")) as u32 + 56 + ahead) / 8 % 64;
        let rows = m.bytes(at("cave") + column * 56, 56).chunks(2).position(|t| t[0] == 0);
        rows.expect("a way through") as i32
    };
    for frame in 41..1400 {
        let middle = (way(&m, 32) * 2 + m.word(at("gap")) as i32) * 4 - 8;
        let speed = m.word(at("speed")) as i16 as i32;
        // where it would stop, as it takes some 14 of speed away in a frame
        let ship = (m.word(at("height")) >> 8) as i32 + speed * speed.abs() / (28 * 256);
        m.board.pad = if ship > middle || frame < 50 { 0x8000 } else { 0 };
        m.run(frame);
    }
    let score = m.word(at("score"));
    assert!(score > 320, "{score}");
    assert_eq!(m.word(at("gap")), 9, "as narrow as it gets");
    let shown = [1, 2, 3, 4].map(|i| m.board.sprites[i * 4 + 2] as u16);
    assert!(score - (shown[0] + shown[1] * 10 + shown[2] * 100) <= 1, "{shown:?}");
    m.board.pad = 0;
    m.run(1500);
    let end = m.word(at("score"));
    m.run(1510);
    assert!(end < score + 20 && m.word(at("score")) == end, "it has crashed");
    m.board.pad = 0x1000; // Start
    m.run(1530);
    assert_eq!(m.word(at("score")), 0, "a new one, which waits for B");
}

/// The title, a start, and a first bomb: it breaks the blocks in its way and none behind them, and burns who
/// dropped it if they stay.
#[test]
fn bomberpunk() {
    let o = game("bomberpunk.neogeo");
    let at = |name: &str| o.symbols.iter().find(|s| s.0 == name).unwrap().1 as usize & 0xFFFF;
    let (board, players) = (at("board"), at("players"));
    let mut m = NeoGeo::new(&o.bytes, Options::default(), NeoRoms::default()).unwrap();
    let frame = |m: &NeoGeo| m.cycle() / timing::TICKS_PER_FRAME;
    let shows = |m: &NeoGeo, name: &str| {
        let rgb = render::picture(m.sys.lspc.frame_buffer.bytes());
        dump(name, 320, 224, &rgb);
        fnv64(FNV_START, &rgb)
    };
    run(&mut m, 30, frame);
    let title = shows(&m, "bomberpunk-title");
    m.input(0, 0x100); // Start
    run(&mut m, 34, frame);
    m.input(0, 0);
    while m.sys.ram.read16(at("clock")).swap_bytes() != 7199 {
        let n = frame(&m);
        assert!(n < 160, "no round begins");
        run(&mut m, n + 1, frame);
    }
    let round = shows(&m, "bomberpunk-round");
    assert_eq!((title, round), (4204448205514454494, 1968326213295285423));
    // the corner's three cells are free, and this block is behind another
    let cell = |m: &NeoGeo, row: usize, column: usize| m.sys.ram.read8(board + row * 16 + column);
    assert_eq!([(1, 1), (1, 2), (2, 1), (2, 2)].map(|(r, c)| cell(&m, r, c) >= 2), [false, false, false, true]);
    for (column, what) in [(1, 7), (2, 7)] {
        m.sys.ram.write8(board + 3 * 16 + column, what);
    }
    m.sys.ram.write8(board + 4 * 16 + 1, 7);
    let n = frame(&m);
    m.input(0, 0x10); // A
    run(&mut m, n + 3, frame);
    m.input(0, 0);
    assert_eq!(cell(&m, 1, 1), 9, "a bomb");
    m.sys.ram.write16(at("bombs"), 2_u16.swap_bytes()); // its fuse
    run(&mut m, n + 8, frame);
    assert_eq!((cell(&m, 1, 1), cell(&m, 3, 1), cell(&m, 4, 1)), (0, 8, 7), "the first block breaks");
    assert_eq!(m.sys.ram.read8(players + 12), 0, "the player has burnt");
    assert_eq!(m.sys.ram.read8(players + 20 + 12), 1, "the others haven't");
}

/// The same on the PlayStation, and its songs are heard.
#[test]
fn bomberpunk_psx() {
    let o = game("bomberpunk.psx");
    let at = |name: &str| o.symbols.iter().find(|s| s.0 == name).unwrap().1 as usize & 0x1F_FFFF;
    let (board, players, clock) = (at("board"), at("players"), at("clock"));
    let (frames, half) = (at("frames"), at("half"));
    let mut m = Psx::new(&o.bytes, None).unwrap();
    let mut loudest = 0;
    // until something is so, at a moment when a frame has just been shown
    let mut until = |m: &mut Psx, what: &str, ready: &dyn Fn(&Psx) -> bool| {
        let end = m.sys.ram.read32(frames) + 200;
        let mut t = Trace::default();
        let mut shown = m.sys.ram.read32(half);
        loop {
            let next = m.cycle() + 1000;
            while m.cycle() < next && m.halted().is_none() {
                m.tick(&mut t);
                if let Some((left, _)) = m.take_sample() {
                    loudest = loudest.max(left);
                }
            }
            assert!(m.take_stop().is_none() && m.halted().is_none(), "{:?}", m.halted());
            let now = m.sys.ram.read32(half);
            if now != shown && ready(m) {
                return std::mem::take(&mut loudest);
            }
            shown = now;
            assert!(m.sys.ram.read32(frames) < end, "no {what}");
        }
    };
    let shows = |m: &Psx, name: &str| {
        let rgb = psx_picture(m);
        dump(name, 320, 240, &rgb);
        fnv64(FNV_START, &rgb)
    };
    until(&mut m, "title", &|m| m.sys.ram.read32(frames) >= 42);
    let title = shows(&m, "bomberpunk-psx-title");
    m.input(0, 8); // Start
    until(&mut m, "start", &|m| m.sys.ram.read8(at("joined")) == 1);
    m.input(0, 0);
    let song = until(&mut m, "round", &|m| m.sys.ram.read16(clock) == 7199);
    assert!(song > 2000, "{song}");
    let round = shows(&m, "bomberpunk-psx-round");
    assert_eq!((title, round), (6793690273839885550, 15386021168904694185));
    let cell = |m: &Psx, row: usize, column: usize| m.sys.ram.read8(board + row * 16 + column);
    assert_eq!([(1, 1), (1, 2), (2, 1), (2, 2)].map(|(r, c)| cell(&m, r, c) >= 2), [false, false, false, true]);
    for (row, column) in [(3, 1), (3, 2), (4, 1)] {
        m.sys.ram.write8(board + row * 16 + column, 7);
    }
    m.input(0, 0x4000); // Cross
    until(&mut m, "bomb", &|m| m.sys.ram.read8(board + 17) == 9);
    m.input(0, 0);
    m.sys.ram.write16(at("bombs"), 2); // its fuse
    until(&mut m, "fire", &|m| m.sys.ram.read8(board + 17) == 0);
    assert_eq!((cell(&m, 3, 1), cell(&m, 4, 1)), (8, 7), "the first block breaks");
    until(&mut m, "end", &|m| m.sys.ram.read8(players + 12) == 0); // the player has burnt
    assert_eq!(m.sys.ram.read8(players + 20 + 12), 1, "the others haven't");
}

/// The same on the Super Nintendo, whose program also loads the sound chip's.
#[test]
fn bomberpunk_snes() {
    let o = game("bomberpunk.snes");
    let at = |name: &str| o.symbols.iter().find(|s| s.0 == name).unwrap().1 as u32;
    let (board, players) = (at("board"), at("players"));
    let mut m = console::Snes::new(&o.bytes);
    let until = |m: &mut console::Snes, what: &str, ready: &dyn Fn(&console::Snes) -> bool| {
        let end = m.frames + 200;
        while !ready(m) {
            assert!(m.frames < end, "no {what}");
            m.run(m.frames + 1);
        }
    };
    let shows = |m: &console::Snes| {
        let b = &m.board;
        [&b.vram[..], &b.colours, &b.sprites].iter().fold(FNV_START, |h, part| fnv64(h, part))
    };
    until(&mut m, "title", &|m| m.board.reg(0x2100) == 15);
    assert_eq!(m.board.sound.len(), 0x7800);
    m.run(m.frames + 10);
    let title = shows(&m);
    m.board.pad = 0x1000; // Start
    m.run(m.frames + 4);
    m.board.pad = 0;
    until(&mut m, "round", &|m| m.word(at("clock")) == 7199);
    let round = shows(&m);
    assert_eq!((title, round), (10241036885659164742, 14131881166196696243));
    assert_eq!(m.board.commands, [0x10, 0x11], "the songs");
    let cell = |m: &console::Snes, row: u32, column: u32| m.bytes(board + row * 16 + column, 1)[0];
    assert_eq!([(1, 1), (1, 2), (2, 1), (2, 2)].map(|(r, c)| cell(&m, r, c) >= 2), [false, false, false, true]);
    for (row, column) in [(3, 1), (3, 2), (4, 1)] {
        m.set(board + row * 16 + column, 7);
    }
    m.board.pad = 0x8000; // B
    m.run(m.frames + 3);
    m.board.pad = 0;
    assert_eq!(cell(&m, 1, 1), 9, "a bomb");
    m.set(at("bombs"), 2); // its fuse
    m.run(m.frames + 8);
    assert_eq!((cell(&m, 1, 1), cell(&m, 3, 1), cell(&m, 4, 1)), (0, 8, 7), "the first block breaks");
    assert_eq!(m.bytes(players + 12, 1)[0], 0, "the player has burnt");
    assert_eq!(m.bytes(players + 20 + 12, 1)[0], 1, "the others haven't");
}

/// On the Game Boy Color, with one player. The machine of the test also sees that video memory is only written in the
/// blank.
#[test]
fn bomberpunk_gameboy() {
    let o = game("bomberpunk.gameboy");
    let (board, players, clock) = (at(&o, "board"), at(&o, "players"), at(&o, "clock"));
    let mut m = handheld::GameBoy::new(&o.bytes, true);
    let until = |m: &mut handheld::GameBoy, what: &str, ready: &dyn Fn(&handheld::GameBoy) -> bool| {
        let end = m.frames + 250;
        while !ready(m) {
            assert!(m.frames < end, "no {what}");
            m.run(m.frames + 1);
        }
    };
    let shows = |m: &handheld::GameBoy| {
        [&m.board.vram[..], &m.board.colours, m.bytes(0xFE00, 160)].iter().fold(FNV_START, |h, part| fnv64(h, part))
    };
    m.run(30);
    let title = shows(&m);
    m.board.pad = 0x80; // Start
    m.run(34);
    m.board.pad = 0;
    until(&mut m, "round", &|m| m.word(clock) == 7199);
    let round = shows(&m);
    assert_eq!((title, round), (13960327365013635260, 19334135179294840));
    let cell = |m: &handheld::GameBoy, row: u16, column: u16| m.bytes(board + row * 16 + column, 1)[0];
    assert_eq!([(1, 1), (1, 2), (2, 1), (2, 2)].map(|(r, c)| cell(&m, r, c) >= 2), [false, false, false, true]);
    for (row, column) in [(3, 1), (3, 2), (4, 1)] {
        m.set(board + row * 16 + column, 7);
    }
    m.board.pad = 0x10; // A
    m.run(m.frames + 3);
    m.board.pad = 0;
    assert_eq!(cell(&m, 1, 1), 9, "a bomb");
    m.set(at(&o, "bombs"), 2); // its fuse
    m.run(m.frames + 8);
    assert_eq!((cell(&m, 1, 1), cell(&m, 3, 1), cell(&m, 4, 1)), (0, 8, 7), "the first block breaks");
    assert_eq!(m.bytes(players + 12, 1)[0], 0, "the player has burnt");
    assert_eq!(m.bytes(players + 20 + 12, 1)[0], 1, "the others haven't");
    // the bots keep up: a frame of the game in each of the screen's
    let (from, left) = (m.frames, m.word(clock));
    m.run(from + 300);
    assert!(left - m.word(clock) >= 298, "{} frames of 300", left - m.word(clock));

    // the first Game Boy is told that it can't
    let mut m = handheld::GameBoy::new(&o.bytes, false);
    m.run(20);
    assert_eq!(m.bytes(0xFF40, 1)[0], 0x81);
    assert!(m.board.vram[0x1800..0x1A40].iter().any(|t| *t != m.board.vram[0x1800]), "some text");
}
