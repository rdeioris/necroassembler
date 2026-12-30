//! The Master System and Game Gear test programs in tests/vm/sms: each ends with $600D at $C000
//! (little-endian, as the Z80 stores HL: $0D at $C000, $60 at $C001), or the number of the first
//! check that failed in $C000.

mod common;

use common::{assemble_for, PASS};
use necro_vm::sms::{Model, Options, Region, Sms, Video};
use necro_vm::{Machine, Trace};

/// Runs `path` on `opts`'s machine for `frames` frames, panicking on any stop, and returns it.
fn run(path: &str, opts: Options, frames: u64) -> Sms {
    run_with(path, opts, frames, |_, _| {})
}

/// The programs that read unmapped ports and lose VDP accesses on purpose: they run without the
/// `unmapped` and `vdplost` breakpoints the machine starts with.
const PROBES: [&str; 2] = ["tests/vm/sms/ports.s", "tests/vm/sms/vdp_access.s"];

/// `run`, calling `each` with the machine and the frame number before each frame.
fn run_with(path: &str, opts: Options, frames: u64, mut each: impl FnMut(&mut Sms, u64)) -> Sms {
    let mut m = Sms::new(&assemble_for("sms", path), opts).unwrap_or_else(|e| panic!("{path}: {e}"));
    if PROBES.contains(&path) {
        m.breakpoints.clear();
    }
    let mut t = Trace::default();
    for frame in 0..frames {
        each(&mut m, frame);
        let end = (frame + 1) * m.frame_ticks();
        while m.cycle() < end {
            m.tick(&mut t);
            if let Some(s) = m.take_stop() {
                panic!("{path} on {opts:?} stopped: {s:?}");
            }
        }
    }
    m
}

/// The result word at $C000.
fn result(m: &Sms) -> u32 {
    m.sys.ram.read16(0) as u32
}

/// The three models, NTSC, export.
fn models() -> [Options; 3] {
    Model::ALL.map(|model| Options { model, video: Video::Ntsc, region: Region::Export, fm: false })
}

#[test]
fn start() {
    for opts in models() {
        let m = run("tests/vm/sms/start.s", opts, 10);
        assert_eq!(result(&m), PASS, "{opts:?}: check {} failed", m.sys.ram.read8(0));
    }
}

#[test]
fn mapper() {
    for opts in models() {
        let m = run("tests/vm/sms/mapper.s", opts, 2);
        assert_eq!(result(&m), PASS, "{opts:?}: check {} failed", m.sys.ram.read8(0));
        assert_eq!(
            (m.sys.cart_ram.read8(0), m.sys.cart_ram.read8(0x4000), m.sys.cart_ram.read8(0x100)),
            (0x11, 0x22, 0x33)
        );
        assert_eq!(m.sys.mapper.regs, [0, 0, 1, 2]);
    }
}

/// Every model and region (the Japanese Master System with its FM unit too).
fn models_and_regions() -> Vec<Options> {
    let mut v = vec![];
    for model in Model::ALL {
        for region in [Region::Export, Region::Japan] {
            v.push(Options { model, video: Video::Ntsc, region, fm: false });
        }
    }
    v.push(Options { model: Model::Sms1, video: Video::Ntsc, region: Region::Japan, fm: true });
    v.push(Options { model: Model::Sms2, video: Video::Pal, region: Region::Export, fm: false });
    v
}

#[test]
fn ports() {
    for opts in models_and_regions() {
        // pad 1's Up held from the start
        let m = run_with("tests/vm/sms/ports.s", opts, 2, |m, f| {
            if f == 0 {
                m.input(0, 0x01)
            }
        });
        assert_eq!(result(&m), PASS, "{opts:?}: check {} failed", m.sys.ram.read8(0));
        let got = |k: usize| m.sys.ram.read8(k);
        let (gg, japan) = (opts.model == Model::Gg, opts.region == Region::Japan);
        assert_eq!([got(2), got(3), got(4)], [if japan { 0x00 } else { 0xC0 }, 0x00, 0xFF], "{opts:?}: TH");
        assert_eq!(got(5), japan as u8, "{opts:?}: the nationalisation check");
        assert_eq!(got(6), 0xFF, "{opts:?}: in $3E");
        let port0 = match (gg, japan) {
            (false, _) => 0xFF,
            (true, false) => 0xC0,
            (true, true) => 0x80,
        };
        assert_eq!(got(7), port0, "{opts:?}: in $00");
        assert_eq!([got(8), got(9)], [if gg { 0xFE } else { 0xFF }, 0xFE], "{opts:?}: $3E's I/O bit");
        let regs: Vec<u8> = (0x0A..0x10).map(got).collect();
        let want = if gg { vec![0x7F, 0xFF, 0x00, 0xFF, 0x00, 0xFF] } else { vec![0xFF; 6] };
        assert_eq!(regs, want, "{opts:?}: in $01-$06");
        assert_eq!(m.sys.vdp.h_latch.is_some(), !japan, "{opts:?}: TH rose on an export console only");
    }
}

#[test]
fn pad() {
    for opts in models() {
        // pad 1 Up and button 1, pad 2 Down, Right and button 2, Reset, before the first tick
        let m = run_with("tests/vm/sms/pad.s", opts, 1, |m, _| {
            m.input(0, 0b01_0001);
            m.input(1, 0b10_1010);
            m.input(2, 0b10);
        });
        assert_eq!(result(&m), PASS, "{opts:?}: check {} failed", m.sys.ram.read8(0));
        let want = match opts.model {
            Model::Sms1 => [0x6E, 0xE5],
            Model::Sms2 => [0x6E, 0xF5],
            Model::Gg => [0xEE, 0xFF],
        };
        assert_eq!([m.sys.ram.read8(2), m.sys.ram.read8(3)], want, "{opts:?}");
    }
}

#[test]
fn pause() {
    for opts in models() {
        // pressed for frames 2-4 and 7-9: two presses, each held over many instructions
        let m = run_with("tests/vm/sms/pause.s", opts, 12, |m, f| match f {
            2 | 7 => m.input(2, 1),
            5 | 10 => m.input(2, 0),
            _ => {}
        });
        let count = m.sys.ram.read8(2);
        if opts.model == Model::Gg {
            assert_eq!((count, result(&m)), (0, 0), "the Game Gear has no NMI");
        } else {
            assert_eq!(result(&m), PASS, "{opts:?}: check {} failed", m.sys.ram.read8(0));
            assert_eq!(count, 2, "{opts:?}: once per press");
        }
    }
}

#[test]
fn vdp_ports() {
    for opts in models() {
        let m = run("tests/vm/sms/vdp_ports.s", opts, 1);
        assert_eq!(result(&m), PASS, "{opts:?}: check {} failed", m.sys.ram.read8(0));
        let cram = m.sys.vdp.cram.bytes();
        let at = |k: &[usize]| k.iter().map(|&k| cram[k]).collect::<Vec<u8>>();
        let picked = [0, 1, 2, 8, 9, 10, 11, 30, 31];
        if opts.model == Model::Gg {
            // the even bytes wait in the latch for their odd one
            assert_eq!(cram.len(), 64);
            assert_eq!(at(&picked), [0x3F, 0x15, 0, 0, 0, 0x34, 0x0F, 0x2A, 0x01], "{opts:?}");
        } else {
            assert_eq!(cram.len(), 32);
            assert_eq!(at(&picked), [0x3F, 0x15, 0x2A, 0x12, 0, 0x34, 0x0F, 0, 0x01], "{opts:?}");
        }
        assert_eq!(m.sys.vdp.regs[10], 0x34, "{opts:?}: register 10 written");
    }
}

#[test]
fn vdp_counters() {
    use necro_vm::sms::timing::{lines, LINE_START_PIXEL, PIXELS_PER_LINE};
    use necro_vm::sms::vdp::counters::{h_counter, v_counter};
    let mut cases = models().to_vec();
    cases.push(Options { video: Video::Pal, ..models()[0] });
    cases.push(Options { video: Video::Pal, ..models()[1] });
    for opts in cases {
        let m = run("tests/vm/sms/vdp_counters.s", opts, 8);
        assert_eq!(result(&m), PASS, "{opts:?}: unfinished");
        let n = lines(opts.video) as usize;
        let ram = m.sys.ram.bytes();
        for (at, height) in [(0x100, 192), (0x300, 224), (0x500, 240)] {
            let height = if opts.model == Model::Sms1 { 192 } else { height };
            // from line 65, the one after the V counter's $40, round the frame
            let want: Vec<u8> = (0..313).map(|k| v_counter(((65 + k) % n) as u16, height, opts.video)).collect();
            assert_eq!(ram[at..at + 313], want[..], "{opts:?}: {height} lines");
        }
        // the samples: 156 pixels apart, from a start the program's timing sets; the H counters fix
        // it to a pixel pair, and the V counters read 35 T-states (52 or 53 pixels) after each latch
        let samples: Vec<(u8, u8)> = (0..16).map(|k| (ram[0x700 + 2 * k], ram[0x701 + 2 * k])).collect();
        let ppl = PIXELS_PER_LINE as usize;
        // a position counts pixels from line 0's start
        let pixel = |pos: usize| ((pos + LINE_START_PIXEL as usize) % ppl) as u16;
        let line = |pos: usize| ((pos / ppl) % n) as u16;
        let fits: Vec<usize> = (0..ppl * n)
            .filter(|&x0| {
                samples.iter().enumerate().all(|(k, &(h, v))| {
                    let at = x0 + 156 * k;
                    h_counter(pixel(at)) == h && [52, 53].iter().any(|d| v_counter(line(at + d), 192, opts.video) == v)
                })
            })
            .collect();
        assert!(!fits.is_empty(), "{opts:?}: {samples:02X?} fit no start");
        assert!(fits.len() <= 2, "{opts:?}: a pixel pair: {fits:?}");
        assert!(fits.iter().all(|&x| line(x) == 65), "{opts:?}: the first latch is on line 65: {fits:?}");
        assert!(samples.iter().any(|s| s.0 >= 0xE9), "{opts:?}: past the H counter's jump");
    }
}

#[test]
fn vdp_int() {
    let mut cases = models().to_vec();
    cases.push(Options { video: Video::Pal, ..models()[1] });
    cases.push(Options { video: Video::Pal, ..models()[0] });
    for opts in cases {
        let m = run("tests/vm/sms/vdp_int.s", opts, 30);
        assert_eq!(result(&m), PASS, "{opts:?}: unfinished");
        let ram = m.sys.ram.bytes();
        let records: Vec<[u8; 3]> =
            (0..21).map(|k| [ram[0x100 + 3 * k], ram[0x101 + 3 * k], ram[0x102 + 3 * k]]).collect();
        let v: Vec<u8> = records.iter().map(|r| r[0]).collect();
        let frame_224 = if opts.model == Model::Sms1 { 0xC1 } else { 0xE1 };
        #[rustfmt::skip]
        let want = [
            0, 1, 2, 3,             // register 10 = 0: every line
            1, 3, 5, 7,             // 1: every other
            5, 11, 17, 23,          // 5
            95, 191, 95, 191,       // 95: twice a frame
            192, 192,               // 192: the line after the active display
            0xC1, 0xC1, frame_224,  // the frame interrupt (msvdp.txt's $C1 and $E1)
        ];
        assert_eq!(v, want, "{opts:?}: the V counter in the handler");
        // the H counter latched about 84 T-states into the handler (126 pixels) after either
        // interrupt, both raised as their line starts (H $F9), so in that line's active display; a
        // HALT's 4 T-states of jitter. BlastEm 1.0 latches $39-$3C after a line interrupt, as here
        // (tools/vm/compare.py; its frame interrupt comes about 26 pixels later, $47-$48: timing.rs)
        for (k, r) in records.iter().enumerate() {
            assert!((0x3A..=0x3C).contains(&r[1]), "{opts:?}: record {k}: H {:02X}h", r[1]);
            assert_eq!(r[2] & 0x1F, 0x1F, "{opts:?}: the status's low bits");
        }
        assert!(records[18..].iter().all(|r| r[2] & 0x80 != 0), "{opts:?}");
        assert!(records[..14].iter().all(|r| r[2] & 0x80 == 0), "{opts:?}");
        assert_eq!(records[14][2] & 0x80, 0x80, "{opts:?}: line 95 of the next frame, after line 193");
        // line 192's interrupt comes as line 192 starts, a line before line 193's frame
        // interrupt; the next frame's handler is still running then and sees it (BlastEm 1.0's
        // records 16 and 17 read $08 and $88 too)
        assert_eq!((records[16][2] & 0x80, records[17][2] & 0x80), (0, 0x80), "{opts:?}");
    }
}

#[test]
fn vdp_access() {
    // the spacings of vdp_access.s's pairs, in T-states between the two writes
    let spacings: Vec<u64> = [11, 12].into_iter().chain(15..=32).collect();
    for opts in models() {
        let m = run("tests/vm/sms/vdp_access.s", opts, 40);
        assert_eq!(result(&m), PASS, "{opts:?}: unfinished");
        let ram = m.sys.ram.bytes();
        assert_eq!(ram[0x100..0x380], m.sys.vdp.vram.bytes()[0x2000..0x2280], "{opts:?}: read back as written");
        // for each spacing, the places (bits 0-7) where the second write landed
        let landed = |at: usize| -> Vec<u8> {
            (0..20)
                .map(|s| {
                    (0..8).fold(0u8, |acc, p| {
                        let k = at + (s * 8 + p) * 2;
                        assert_eq!(ram[k], 0xA5, "{opts:?}: a first write always lands");
                        acc | ((ram[k + 1] == 0x5A) as u8) << p
                    })
                })
                .collect()
        };
        let (active, border) = (landed(0x100), landed(0x240));
        assert!(border.iter().all(|&l| l == 0xFF), "{opts:?}: outside the active display all land: {border:02X?}");
        for (s, l) in spacings.iter().zip(&active) {
            if *s >= 26 {
                assert_eq!(*l, 0xFF, "{opts:?}: {s} T-states apart always land");
            }
        }
        assert_eq!(active, ACCESS_PINNED, "{opts:?}");
    }
}

/// Where vdp_access.s's second writes landed in the active display, per spacing (bit p: place p),
/// as this VDP has it now (`sms/timing.rs`'s slots); Task 26 compares BlastEm's.
#[rustfmt::skip]
const ACCESS_PINNED: [u8; 20] = [
    0x11, 0x88, // 11, 12
    0x53, 0xCD, 0x5B, 0x5D, 0x5A, 0x7A, 0xAF, 0xFF, 0xBF, 0xFF, 0xFF, // 15-25
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, // 26-32
];

/// The active display of `m`'s frame buffer, 256 x 192 words, as bytes.
fn active_area(m: &Sms) -> Vec<u8> {
    use necro_vm::sms::vdp::render::FB_ACTIVE_X;
    let v = &m.sys.vdp;
    (0..192).flat_map(|y| (0..256).flat_map(move |x| v.fb(FB_ACTIVE_X + x, y).to_le_bytes())).collect()
}

#[test]
fn vdp_render() {
    use necro_vm::sms::vdp::render::{FB_ACTIVE_X, FROM_BACKDROP, FROM_BACKGROUND};
    for opts in models() {
        let m = run("tests/vm/sms/vdp_render.s", opts, 4);
        assert_eq!(result(&m), PASS, "{opts:?}: unfinished");
        let v = &m.sys.vdp;
        let backdrop = v.colour(16 + 3);
        // (outside the Game Gear's window)
        for y in [0, 100, 191].into_iter().filter(|_| opts.model != Model::Gg) {
            for x in 0..8 {
                assert_eq!(v.fb(FB_ACTIVE_X + x, y) & 0xCFFF, FROM_BACKDROP | backdrop, "{opts:?}: the left column");
            }
            assert_eq!(v.fb(FB_ACTIVE_X + 8, y) >> 14, FROM_BACKGROUND >> 14, "{opts:?}");
        }
        assert_eq!(m.sys.ram.read8(2) & 0x60, 0x60, "{opts:?}: overflow and collision in the status");
        let hash = necro_vm::fnv64(necro_vm::FNV_START, &active_area(&m));
        // the first Master System zooms four sprites a line; the Game Gear reads the same CRAM
        // bytes as 12-bit colours
        let want = match opts.model {
            Model::Sms1 => RENDER_HASH_SMS1,
            Model::Sms2 => RENDER_HASH,
            Model::Gg => RENDER_HASH_GG,
        };
        assert_eq!(hash, want, "{opts:?}: {hash:016X}");
    }
}

/// vdp_render.s's active display on the Master System II, as this renderer draws it; Task 26
/// compares MAME's picture.
const RENDER_HASH: u64 = 0xBBF1_6457_1550_13AA;
/// The same on the first Master System.
const RENDER_HASH_SMS1: u64 = 0xDF50_0A20_A618_F043;
/// The same on the Game Gear: the 160 x 144 window of it (outside, blank) in 12-bit colours. Was
/// 0xA256_0A7F_C42C_949C before the window was cut out: the whole 256 x 192 drawn.
const RENDER_HASH_GG: u64 = 0xDC43_2D86_30F6_BD21;

/// vdp_legacy.s's modes: for each model, each mode's last frame's active display hashed, and the
/// status read at its end.
#[test]
fn vdp_legacy() {
    for opts in models() {
        // at each frame's end: the mode set ($C002) and the active display's hash
        let mut ends: Vec<(u8, u64)> = vec![];
        let m = run_with("tests/vm/sms/vdp_legacy.s", opts, 40, |m, f| {
            if f > 0 {
                ends.push((m.sys.ram.read8(2), necro_vm::fnv64(necro_vm::FNV_START, &active_area(m))));
            }
        });
        assert_eq!(result(&m), PASS, "{opts:?}: unfinished");
        // a mode's frame is whole when the mode was already set at the frame before's end
        let mut by_mode = [0u64; 8];
        for w in ends.windows(2) {
            if w[0].0 == w[1].0 {
                by_mode[w[1].0 as usize] = w[1].1;
            }
        }
        let statuses: Vec<u8> = (1..8).map(|k| m.sys.ram.read8(0x10 + k) & 0x7F).collect();
        // the fifth sprite (number 4) on line 60 and the early clock sprite over the first; Text
        // leaves the status's low bits as they were
        for k in [0, 2, 3, 4, 6] {
            assert_eq!(statuses[k] & 0x5F, 0x44, "{opts:?}: mode {}: {statuses:02X?}", k + 1);
        }
        assert_eq!(statuses[1] & 0x40, 0, "{opts:?}: Text has no sprites");
        assert_eq!(statuses[1], 0x04, "{opts:?}: Text's status: the number left by mode 1");
        // the fixed palette and the TMS9918 modes are the same on both Master Systems; the Game Gear
        // shows CRAM's colours 16-31, in Text and the invalid text mode alike
        let want = if opts.model == Model::Gg { LEGACY_HASHES_GG } else { LEGACY_HASHES };
        assert_eq!(by_mode[1..], want, "{opts:?}: {:016X?}", &by_mode[1..]);
    }
}

/// vdp_legacy.s's modes 1-7 on the Master Systems, as this renderer draws them; Task 26 compares
/// MAME's pictures.
const LEGACY_HASHES: [u64; 7] = [
    0x994B_ACE9_8087_39C8,
    0x31CD_C7D8_1C2B_3179,
    0x8CE6_4A4A_DE35_254F,
    0x7868_67CB_4466_303D,
    0x068A_FBC5_ACF2_0D0E,
    0x846A_AE94_3D74_4A85,
    0x0017_0459_F190_B0EF,
];
/// The same on the Game Gear: CRAM's colours 16-31, the 160 x 144 window (outside, blank).
const LEGACY_HASHES_GG: [u64; 7] = [
    0x560F_137D_5ECF_E6E9,
    0xC3F8_B136_3037_7D85,
    0x4852_EB40_9F88_4915,
    0x3156_F67F_45F6_323D,
    0xFF6B_CF87_0ADE_1FD9,
    0xC3F8_B136_3037_7D85,
    0x80D2_D76C_5F64_AAAD,
];

#[test]
fn gg() {
    use necro_vm::sms::vdp::render::{FB_ACTIVE_X, FROM_BACKGROUND, KIND_ACTIVE, KIND_BLANK};
    let opts = models()[2];
    assert_eq!(opts.model, Model::Gg);
    let m = run("tests/vm/sms/gg.s", opts, 4);
    assert_eq!(result(&m), PASS, "unfinished");
    let ram = m.sys.ram.bytes();
    assert_eq!([ram[2], ram[3]], [0xC0, 0xC0], "$00: export, NTSC, Start up; the write ignored");
    assert_eq!(ram[4..10], [0x7F, 0xFF, 0x00, 0xFF, 0x00, 0xFF], "$01-$06 at power-on");
    assert_eq!(ram[10..16], [0x11, 0x22, 0x33, 0x44, 0x55, 0x5A], "$01-$06 read back as written");
    // CRAM: the colours as written in pairs, then the latch carried to another colour's odd byte
    let v = &m.sys.vdp;
    let colour = |i: u16| (i & 15) << 8 | (i * 17) & 0xFF;
    for i in (0..32).filter(|&i| i != 18) {
        assert_eq!(v.cram.read16(i as usize * 2), colour(i), "colour {i}");
    }
    assert_eq!(v.cram.read16(36), 0x0756, "colour 18: the latched $56 with the odd $07");
    // the window: active display pixels 48-207 of lines 24-167; column x shows colour x mod 8 + 1
    let px = |x: usize, y: usize| v.fb(FB_ACTIVE_X + x, y);
    let shown = |x: usize| KIND_ACTIVE | FROM_BACKGROUND | colour(x as u16 % 8 + 1);
    for y in [24, 100, 167] {
        assert_eq!((px(47, y), px(48, y), px(207, y), px(208, y)), (KIND_BLANK, shown(48), shown(207), KIND_BLANK));
    }
    for x in [48, 100, 207] {
        assert_eq!((px(x, 23), px(x, 24), px(x, 167), px(x, 168)), (KIND_BLANK, shown(x), shown(x), KIND_BLANK));
    }
    // nothing else: no border, every pixel outside the window blank
    let lit = (0..262).flat_map(|y| (0..342).map(move |x| (x, y))).filter(|&(x, y)| v.fb(x, y) != KIND_BLANK).count();
    assert_eq!(lit, 160 * 144);
}
