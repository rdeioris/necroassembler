//! necro-vm on the command line, for comparing with MAME (tools/vm/compare.py):
//!
//!     necro-vm trace PROGRAM.EXE [--bios openbios.bin --symbols openbios.sym] [--cycles N]
//!                                [--out trace.txt] [--ram ram.bin] [--wav audio.wav]
//!
//! Runs the PlayStation for N cycles (default 2 frames) and writes "cycle pc" for every
//! instruction that finishes, from the first time the EXE's entry point does on, then the 2 MB
//! of RAM. With --wav, the SPU's samples (one every 768 cycles) go to a 16-bit stereo 44 100 Hz
//! WAV file. Stops early, with the reason on stderr, if the machine halts.
//!
//!     necro-vm --target genesis ROM.BIN [--frames N] [--trace FILE] [--dump DIR]
//!
//! Runs the Mega Drive from reset for N frames of time (default 2; a frame is 262 lines of 3420
//! master clocks) and writes "cycle pc" for every instruction that finishes (the cycle of its last
//! clock; a first line "# first instruction starts at cycle N" says when reset ended), then work
//! RAM, VRAM, CRAM, VSRAM and the frame buffer to DIR as ram.bin, vram.bin, cram.bin, vsram.bin
//! and frame.bin (320x240 big-endian words: bits 8-0 BBBGGGRRR, bits 10-9 the shade).
//!
//!     necro-vm --target amiga ROM.BIN [--frames N | --cycles N] [--trace FILE] [--dump DIR]
//!
//! Runs the A500 from power-on with ROM.BIN (the stand-in Kickstart with a program in it) for N
//! frames of time (default 2; a frame is 142,102 68000 clocks) or N 68000 clocks, writes "cycle pc"
//! for every instruction that finishes, as for the Mega Drive, then chip RAM and the frame buffer
//! to DIR as chip.bin (512 KB) and frame.bin (800x572 little-endian words, 12-bit RGB: two columns
//! per low-res pixel and two rows per line, from pixel $3C of line $1A) and slots.bin (the owner of
//! every colour clock of the frame, 227 a line, `Owner::code`'s bytes).

use necro_vm::amiga::Amiga;
use necro_vm::genesis::timing::{LINES, MCLK_PER_CPU, MCLK_PER_LINE};
use necro_vm::genesis::Genesis;
use necro_vm::psx::symbols::Symbols;
use necro_vm::psx::{Bios, Psx};
use necro_vm::{Machine, Trace};
use std::io::Write;
use std::process::exit;

fn fail(msg: &str) -> ! {
    eprintln!("necro-vm: {msg}");
    exit(1)
}

/// The options after the positional arguments, `--name value` each.
fn options(args: &[String]) -> std::collections::HashMap<String, String> {
    let mut opt = std::collections::HashMap::new();
    let mut k = 0;
    while k < args.len() {
        let Some(name) = args[k].strip_prefix("--") else { fail(&format!("unexpected argument '{}'", args[k])) };
        let Some(v) = args.get(k + 1) else { fail(&format!("--{name} needs a value")) };
        opt.insert(name.to_string(), v.clone());
        k += 2;
    }
    opt
}

fn create(p: &str) -> Box<dyn Write> {
    Box::new(std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(&format!("{p}: {e}")))))
}

/// The 68000 clocks in `frames` frames from reset, rounded up.
fn genesis_cycles(frames: u64) -> u64 {
    (frames * LINES as u64 * MCLK_PER_LINE as u64).div_ceil(MCLK_PER_CPU as u64)
}

fn genesis(args: &[String]) {
    const USAGE: &str = "usage: necro-vm --target genesis ROM.BIN [--frames N] [--trace FILE] [--dump DIR]";
    let Some(rom) = args.first() else { fail(USAGE) };
    let opt = options(&args[1..]);
    let rom = std::fs::read(rom).unwrap_or_else(|e| fail(&format!("{rom}: {e}")));
    let frames: u64 =
        opt.get("frames").map(|c| c.parse().unwrap_or_else(|_| fail("--frames: not a number"))).unwrap_or(2);
    let mut g = Genesis::new(&rom).unwrap_or_else(|e| fail(&e));
    g.breakpoints.clear();
    let mut out = opt.get("trace").map(|p| create(p));
    let mut trace = Trace::default();
    let cycles = genesis_cycles(frames);
    let mut started = false;
    while g.cycle() < cycles {
        g.tick(&mut trace);
        if !started && g.cpu.opcode().is_some() {
            started = true;
            if let Some(out) = out.as_mut() {
                writeln!(out, "# first instruction starts at cycle {}", g.cycle() - 1).unwrap();
            }
        }
        if let Some(why) = g.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", g.cycle());
            break;
        }
        if let (Some(pc), Some(out)) = (g.retired(), out.as_mut()) {
            writeln!(out, "{} {pc:08X}", g.cycle() - 1).unwrap();
        }
    }
    if let Some(out) = out.as_mut() {
        out.flush().unwrap();
    }
    if let Some(dir) = opt.get("dump") {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("{dir}: {e}")));
        let v = &g.sys.vdp;
        for (name, mem) in
            [("ram", &g.sys.ram), ("vram", &v.vram), ("cram", &v.cram), ("vsram", &v.vsram), ("frame", &v.frame_buffer)]
        {
            let p = std::path::Path::new(dir).join(format!("{name}.bin"));
            std::fs::write(&p, mem.bytes()).unwrap_or_else(|e| fail(&format!("{}: {e}", p.display())));
        }
    }
}

fn amiga(args: &[String]) {
    const USAGE: &str = "usage: necro-vm --target amiga ROM.BIN [--frames N | --cycles N] [--trace FILE] [--dump DIR]";
    let Some(rom) = args.first() else { fail(USAGE) };
    let opt = options(&args[1..]);
    let rom = std::fs::read(rom).unwrap_or_else(|e| fail(&format!("{rom}: {e}")));
    let number = |name: &str| {
        opt.get(name).map(|c| c.parse::<u64>().unwrap_or_else(|_| fail(&format!("--{name}: not a number"))))
    };
    let cycles = number("cycles").unwrap_or(number("frames").unwrap_or(2) * necro_vm::amiga::timing::TICKS_PER_FRAME);
    let mut m = Amiga::new(&rom).unwrap_or_else(|e| fail(&e));
    let mut out = opt.get("trace").map(|p| create(p));
    let mut trace = Trace::default();
    let mut started = false;
    while m.cycle() < cycles {
        m.tick(&mut trace);
        if !started && m.cpu.opcode().is_some() {
            started = true;
            if let Some(out) = out.as_mut() {
                writeln!(out, "# first instruction starts at cycle {}", m.cycle() - 1).unwrap();
            }
        }
        if let Some(why) = m.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", m.cycle());
            break;
        }
        if let (Some(pc), Some(out)) = (m.retired(), out.as_mut()) {
            writeln!(out, "{} {pc:08X}", m.cycle() - 1).unwrap();
        }
    }
    if let Some(out) = out.as_mut() {
        out.flush().unwrap();
    }
    if let Some(dir) = opt.get("dump") {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("{dir}: {e}")));
        for (name, mem) in [("chip", &m.sys.chip), ("frame", &m.sys.denise.frame), ("slots", &m.sys.agnus.slots)] {
            let p = std::path::Path::new(dir).join(format!("{name}.bin"));
            std::fs::write(&p, mem.bytes()).unwrap_or_else(|e| fail(&format!("{}: {e}", p.display())));
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--target") {
        match args.get(1).map(String::as_str) {
            Some("genesis") => return genesis(&args[2..]),
            Some("amiga") => return amiga(&args[2..]),
            Some("psx") => {}
            _ => fail("--target: genesis, amiga or psx"),
        }
    }
    let args: Vec<String> =
        if args.first().map(String::as_str) == Some("--target") { args[2..].to_vec() } else { args };
    if args.first().map(String::as_str) != Some("trace") || args.len() < 2 {
        fail(concat!(
            "usage: necro-vm trace PROGRAM.EXE [--bios FILE --symbols FILE] [--cycles N] [--out FILE] [--ram FILE] ",
            "[--wav FILE]"
        ));
    }
    let opt = options(&args[2..]);
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    let exe = read(&args[1]);
    let bios = opt.get("bios").map(|p| Bios {
        rom: read(p),
        symbols: opt.get("symbols").map(|s| Symbols::parse(&String::from_utf8_lossy(&read(s)))).unwrap_or_default(),
    });
    let cycles: u64 =
        opt.get("cycles").map(|c| c.parse().unwrap_or_else(|_| fail("--cycles: not a number"))).unwrap_or(2 * 571_212);
    let mut psx = Psx::new(&exe, bios).unwrap_or_else(|e| fail(&e));
    psx.breakpoints.clear();
    let entry = psx.exe.pc;
    let mut out: Box<dyn Write> = match opt.get("out") {
        Some(p) => create(p),
        None => Box::new(std::io::BufWriter::new(std::io::stdout())),
    };
    let mut trace = Trace::default();
    let mut started = false;
    let mut audio = Vec::new();
    while psx.cycle() < cycles {
        psx.tick(&mut trace);
        if let Some((l, r)) = psx.take_sample() {
            audio.extend([l, r]);
        }
        if let Some(why) = psx.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", psx.cycle());
            break;
        }
        if let Some(pc) = psx.retired() {
            started |= pc == entry;
            if started {
                writeln!(out, "{} {pc:08X}", psx.cycle() - 1).unwrap();
            }
        }
    }
    out.flush().unwrap();
    if let Some(p) = opt.get("ram") {
        std::fs::write(p, psx.sys.ram.bytes()).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("wav") {
        std::fs::write(p, wav(&audio)).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
}

/// A 16-bit stereo 44 100 Hz WAV file of interleaved left, right samples.
fn wav(samples: &[i16]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend(b"RIFF");
    w.extend((36 + data).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes()); // PCM
    w.extend(2u16.to_le_bytes()); // channels
    w.extend(44_100u32.to_le_bytes());
    w.extend((44_100u32 * 4).to_le_bytes()); // bytes a second
    w.extend(4u16.to_le_bytes()); // bytes a frame
    w.extend(16u16.to_le_bytes()); // bits a sample
    w.extend(b"data");
    w.extend(data.to_le_bytes());
    samples.iter().for_each(|s| w.extend(s.to_le_bytes()));
    w
}

#[cfg(test)]
mod tests {
    use super::{genesis_cycles, wav};

    #[test]
    fn a_genesis_frame_is_262_lines_of_3420_master_clocks() {
        assert_eq!(genesis_cycles(1), 128_006, "128,005.7 rounded up");
        assert_eq!(genesis_cycles(7), 896_040);
    }

    #[test]
    fn a_wav_header_and_the_samples_after_it() {
        let w = wav(&[1, -1, 0x1234, 0]);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([w[20], w[21]]), 1, "PCM");
        assert_eq!(u16::from_le_bytes([w[22], w[23]]), 2, "channels");
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 44_100);
        assert_eq!(u32::from_le_bytes(w[28..32].try_into().unwrap()), 176_400, "bytes a second");
        assert_eq!(u16::from_le_bytes([w[32], w[33]]), 4, "block align");
        assert_eq!(u16::from_le_bytes([w[34], w[35]]), 16, "bits a sample");
        assert_eq!(&w[36..40], b"data");
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 8);
        assert_eq!(&w[44..], &[1, 0, 0xFF, 0xFF, 0x34, 0x12, 0, 0]);
    }
}
