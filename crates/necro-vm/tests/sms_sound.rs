//! Sound on the Master System and the Game Gear: the PSG through its ports, the samples' spacing,
//! the Game Gear's stereo, the FM unit's detection through $F2, what $F2 lets be heard, the
//! `fmkey` breakpoints, and a replay from a snapshot taken mid-sample (tests/vm/sms/fm.s).

mod common;

use common::{assemble_for, PASS};
use necro_vm::sms::{Breakpoint, Model, Options, Region, Sms, Video};
use necro_vm::{Machine, Stop, Timeline, Trace};

/// The Japanese Master System with its FM unit.
fn smsj() -> Options {
    Options { model: Model::Sms1, video: Video::Ntsc, region: Region::Japan, fm: true }
}

fn sms2() -> Options {
    Options { model: Model::Sms2, video: Video::Ntsc, region: Region::Export, fm: false }
}

/// A ROM with `code` at $0000, then `JR $` at its end.
fn rom(code: &[u8]) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[..code.len()].copy_from_slice(code);
    rom[code.len()..code.len() + 2].copy_from_slice(&[0x18, 0xFE]);
    rom
}

/// `OUT (port),A` for each (port, value).
fn outs(writes: &[(u8, u8)]) -> Vec<u8> {
    writes.iter().flat_map(|&(p, v)| [0x3E, v, 0xD3, p]).collect()
}

/// `n` ticks; the samples made, with the cycle each was taken after.
fn ticks(m: &mut Sms, t: &mut Trace, n: u64) -> Vec<(u64, (i16, i16))> {
    let mut out = vec![];
    for _ in 0..n {
        m.tick(t);
        if let Some(s) = m.take_sample() {
            out.push((m.cycle(), s));
        }
        assert_eq!(m.take_stop(), None);
    }
    out
}

#[test]
fn a_psg_tone_makes_samples_72_ticks_apart() {
    // tone 0 period $0FE at volume 0
    let mut m = Sms::new(&rom(&outs(&[(0x7F, 0x8E), (0x7F, 0x0F), (0x7F, 0x90)])), sms2()).unwrap();
    let mut t = Trace::on();
    let out = ticks(&mut m, &mut t, 72 * 1000);
    assert_eq!(out.len(), 1000);
    assert!(out.iter().enumerate().all(|(k, (c, _))| *c == 72 * (k as u64 + 1)));
    assert_eq!(m.samples_before(72 * 1000), 1000);
    assert_eq!(m.samples_before(72 * 1000 - 1), 999);
    let loud = out.iter().filter(|(_, (l, _))| l.unsigned_abs() > 1000).count();
    assert!(loud > 900, "the tone swings: {loud}");
    assert!(out.iter().all(|(_, (l, r))| l == r), "mono on the Master System");
    let psg: Vec<&str> = t.points.iter().filter(|p| p.lane == necro_vm::Lane::Psg).map(|p| p.text.as_str()).collect();
    assert_eq!(psg, ["tone 0 period 0FEh", "volume 0 0"]);
}

#[test]
fn the_game_gears_stereo_register_pans_the_psg() {
    let gg = Options { model: Model::Gg, ..sms2() };
    // tone 0 to the right only, tone 1 to the left only, both at volume 0
    let code =
        outs(&[(0x06, 0x21), (0x7F, 0x8E), (0x7F, 0x0F), (0x7F, 0x90), (0x7F, 0xA7), (0x7F, 0x1F), (0x7F, 0xB0)]);
    let mut m = Sms::new(&rom(&code), gg).unwrap();
    let out = ticks(&mut m, &mut Trace::default(), 72 * 2000);
    let late = &out[200..];
    assert!(late.iter().any(|(_, (l, r))| l != r), "the sides differ");
    let zero_crossings =
        |side: fn(&(i16, i16)) -> i16| late.windows(2).filter(|w| (side(&w[0].1) < 0) != (side(&w[1].1) < 0)).count();
    // tone 1's period $1F7 is about half tone 0's frequency
    let (l, r) = (zero_crossings(|s| s.0), zero_crossings(|s| s.1));
    assert!(r > l * 3 / 2 && r < l * 5 / 2, "right {r}, left {l}");
    assert_eq!(m.sys.sound.psg.stereo(), 0x21);
}

/// LD A,v; OUT ($F2),A; IN A,($F2); LD ($C000),A.
fn f2_roundtrip(v: u8, memctl: u8) -> Vec<u8> {
    let mut c = outs(&[(0x3E, memctl), (0xF2, v)]);
    c.extend([0xDB, 0xF2, 0x32, 0x00, 0xC0]);
    c
}

#[test]
fn f2_reads_back_with_the_fm_unit_only() {
    for memctl in [0xAB, 0xAF] {
        let mut m = Sms::new(&rom(&f2_roundtrip(0x01, memctl)), smsj()).unwrap();
        ticks(&mut m, &mut Trace::default(), 200);
        assert_eq!(m.sys.ram.read8(0) & 7, 1, "$3E = {memctl:02X}");
        // without the unit an export console reads %10 in bits 1-0, and the read is no `unmapped`
        let mut m = Sms::new(&rom(&f2_roundtrip(0x01, memctl)), sms2()).unwrap();
        ticks(&mut m, &mut Trace::default(), 200);
        assert_eq!(m.take_stop(), None, "$3E = {memctl:02X}");
        assert_eq!(m.sys.ram.read8(0) & 3, 2, "no FM unit: %10");
        let japan = Options { fm: false, ..smsj() };
        let mut m = Sms::new(&rom(&f2_roundtrip(0x01, memctl)), japan).unwrap();
        ticks(&mut m, &mut Trace::default(), 200);
        assert_eq!(m.take_stop(), None, "$3E = {memctl:02X}");
        assert_ne!(m.sys.ram.read8(0) & 7, 1, "no FM unit: not read back");
    }
}

/// Channel 1 keyed (A4, piano), with $F2 = `control` first.
fn fm_key(control: u8) -> Vec<u8> {
    let mut c = outs(&[(0xF2, control)]);
    for (r, v) in [(0x10, 0x22), (0x30, 0x30), (0x20, 0x19)] {
        c.extend(outs(&[(0xF0, r), (0xF1, v)]));
        c.extend([0x06, 0x08, 0x10, 0xFE]); // LD B,8; DJNZ $
    }
    c
}

#[test]
fn an_fm_key_on_is_heard_only_when_f2_selects_the_fm() {
    for (control, heard) in [(0, false), (1, true), (2, false), (3, true)] {
        let mut m = Sms::new(&rom(&fm_key(control)), smsj()).unwrap();
        let out = ticks(&mut m, &mut Trace::default(), 72 * 2000);
        let loud = out.iter().filter(|(_, (l, _))| l.unsigned_abs() > 200).count();
        assert_eq!(loud > 100, heard, "$F2 = {control}: {loud}");
    }
}

#[test]
fn fmkey_breakpoints_stop_on_the_key_on() {
    for (bp, why) in [("fmkey", "fmkey (fmkey:1)"), ("fmkey:1", "fmkey:1")] {
        let mut m = Sms::new(&rom(&fm_key(1)), smsj()).unwrap();
        m.breakpoints.push(Breakpoint::parse(bp).unwrap());
        let mut t = Trace::default();
        let stop = loop {
            m.tick(&mut t);
            if let Some(s) = m.take_stop() {
                break s;
            }
            assert!(m.cycle() < 10_000, "{bp} never hit");
        };
        assert_eq!(stop, Stop::Breakpoint(why.into()));
        assert_eq!(m.cycle() % 72, 0, "seen at a sample's end");
    }
    let mut m = Sms::new(&rom(&fm_key(1)), smsj()).unwrap();
    m.breakpoints.push(Breakpoint::parse("fmkey:2").unwrap());
    m.breakpoints.push(Breakpoint::parse("fmkey:BD").unwrap());
    ticks(&mut m, &mut Trace::default(), 10_000);
}

/// fm.s to its end on `opts`'s machine; the machine and the FM lane's texts of the whole run.
fn fm_s(opts: Options) -> (Sms, Vec<String>, Vec<(i16, i16)>) {
    // with the breakpoints the machine starts with: the detection is no `unmapped` access
    let mut m = Sms::new(&assemble_for("sms", "tests/vm/sms/fm.s"), opts).unwrap();
    let mut fm = vec![];
    let mut samples = vec![];
    for _ in 0..3 {
        let mut t = Trace::on();
        let n = m.frame_ticks();
        samples.extend(ticks(&mut m, &mut t, n).into_iter().map(|(_, s)| s));
        assert_eq!(m.take_stop(), None, "{opts:?}");
        fm.extend(t.points.iter().filter(|p| p.lane == necro_vm::Lane::Fm).map(|p| p.text.clone()));
    }
    (m, fm, samples)
}

#[test]
fn fm_s_finds_the_unit_and_plays_it_on_the_japanese_master_system() {
    let (m, fm, samples) = fm_s(smsj());
    assert_eq!(m.sys.ram.read16(0) as u32, PASS, "check {} failed", m.sys.ram.read8(0));
    assert_eq!((m.sys.ram.read8(2), m.sys.ram.read8(3)), (1, 3), "found; $F2 reads back 3");
    for text in ["ch1 key on: 3 (piano), A4", "rhythm on: BD SD HH", "BD hit", "SD hit", "HH hit", "SD off"] {
        assert!(fm.iter().any(|s| s == text), "{text}: {fm:?}");
    }
    assert!(!fm.iter().any(|s| s.contains("too soon")), "{fm:?}");
    assert!(samples.iter().filter(|s| s.0.unsigned_abs() > 1000).count() > 1000);
}

#[test]
fn fm_s_finds_no_unit_on_an_export_master_system() {
    let (m, fm, samples) = fm_s(sms2());
    assert_eq!(m.sys.ram.read16(0) as u32, PASS, "check {} failed", m.sys.ram.read8(0));
    assert_eq!(m.sys.ram.read8(2), 0, "absent");
    assert!(fm.is_empty(), "{fm:?}");
    assert!(m.sys.sound.fm.is_none());
    assert!(samples.iter().filter(|s| s.0.unsigned_abs() > 1000).count() > 1000, "the PSG tone");
}

/// fm.s plays the PSG and the FM unit. A replay from a snapshot taken in the middle of a sample
/// (every 100,000 cycles, which 72 doesn't divide) makes the same state and the same audio log.
#[test]
fn a_replay_from_a_snapshot_mid_sample_makes_the_same_audio() {
    const RUN: u64 = 180_000;
    let mut t = Timeline::new(Sms::new(&assemble_for("sms", "tests/vm/sms/fm.s"), smsj()).unwrap());
    t.run(RUN);
    let first = t.audio.clone();
    let hash = t.m.state_hash();
    assert_eq!(first.len(), 2 * (RUN / 72) as usize);
    assert!(first.iter().filter(|&&v| v.unsigned_abs() > 1000).count() > 1000, "fm.s is playing");
    let snap = 100_000;
    assert_ne!(snap % 72, 0);
    assert!(t.snapshot_cycles().contains(&snap), "{:?}", t.snapshot_cycles());
    let at = snap + 5;
    assert_eq!(at / 72, snap / 72, "the same sample");
    t.seek(at);
    t.set_input(0, 0);
    assert_eq!(t.audio.len(), 2 * (at / 72) as usize);
    t.run(RUN - at);
    assert_eq!(t.cycle(), RUN);
    assert!(t.audio == first, "the audio after the snapshot differs");
    assert_eq!(t.m.state_hash(), hash, "the state after the replay differs");
}
