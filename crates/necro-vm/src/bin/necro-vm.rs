//! necro-vm on the command line, for comparing with MAME (tools/vm/compare.py):
//!
//!     necro-vm trace PROGRAM.EXE [--bios openbios.bin --symbols openbios.sym] [--cycles N]
//!                                [--out trace.txt] [--ram ram.bin] [--wav audio.wav]
//!
//! Runs the PlayStation for N cycles (default 2 frames) and writes "cycle pc" for every
//! instruction that finishes, from the first time the EXE's entry point does on, then the 2 MB
//! of RAM. With --wav, the SPU's samples (one every 768 cycles) go to a 16-bit stereo 44 100 Hz
//! WAV file. Stops early, with the reason on stderr, if the machine halts.

use necro_vm::psx::symbols::Symbols;
use necro_vm::psx::{Bios, Psx};
use necro_vm::{Machine, Trace};
use std::io::Write;
use std::process::exit;

fn fail(msg: &str) -> ! {
    eprintln!("necro-vm: {msg}");
    exit(1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("trace") || args.len() < 2 {
        fail(concat!(
            "usage: necro-vm trace PROGRAM.EXE [--bios FILE --symbols FILE] [--cycles N] [--out FILE] [--ram FILE] ",
            "[--wav FILE]"
        ));
    }
    let mut opt = std::collections::HashMap::new();
    let mut k = 2;
    while k < args.len() {
        let Some(name) = args[k].strip_prefix("--") else { fail(&format!("unexpected argument '{}'", args[k])) };
        let Some(v) = args.get(k + 1) else { fail(&format!("--{name} needs a value")) };
        opt.insert(name.to_string(), v.clone());
        k += 2;
    }
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    let exe = read(&args[1]);
    let bios = opt.get("bios").map(|p| Bios {
        rom: read(p),
        symbols: opt.get("symbols").map(|s| Symbols::parse(&String::from_utf8_lossy(&read(s)))).unwrap_or_default(),
    });
    let cycles: u64 = opt.get("cycles").map(|c| c.parse().unwrap_or_else(|_| fail("--cycles: not a number"))).unwrap_or(2 * 571_212);
    let mut psx = Psx::new(&exe, bios).unwrap_or_else(|e| fail(&e));
    psx.breakpoints.clear();
    let entry = psx.exe.pc;
    let mut out: Box<dyn Write> = match opt.get("out") {
        Some(p) => Box::new(std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(&format!("{p}: {e}"))))),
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
    use super::wav;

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
