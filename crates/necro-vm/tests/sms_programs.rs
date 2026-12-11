//! The Master System and Game Gear test programs in tests/vm/sms: each ends with $600D at $C000
//! (little-endian, as the Z80 stores HL: $0D at $C000, $60 at $C001), or the number of the first
//! check that failed in $C000.

mod common;

use common::{assemble_for, PASS};
use necro_vm::sms::{Model, Options, Region, Sms, Video};
use necro_vm::{Machine, Trace};

/// Runs `path` on `opts`'s machine for `frames` frames, panicking on any stop, and returns it.
fn run(path: &str, opts: Options, frames: u64) -> Sms {
    let mut m = Sms::new(&assemble_for("sms", path), opts).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut t = Trace::default();
    let cycles = frames * m.frame_ticks();
    while m.cycle() < cycles {
        m.tick(&mut t);
        if let Some(s) = m.take_stop() {
            panic!("{path} on {opts:?} stopped: {s:?}");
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
