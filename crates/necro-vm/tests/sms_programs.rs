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

/// `run`, calling `each` with the machine and the frame number before each frame.
fn run_with(path: &str, opts: Options, frames: u64, mut each: impl FnMut(&mut Sms, u64)) -> Sms {
    let mut m = Sms::new(&assemble_for("sms", path), opts).unwrap_or_else(|e| panic!("{path}: {e}"));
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
