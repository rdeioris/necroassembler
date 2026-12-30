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
//!     necro-vm --target genesis ROM.BIN [--frames N] [--trace FILE] [--dump DIR] [--wav FILE]
//!
//! Runs the Mega Drive from reset for N frames of time (default 2; a frame is 262 lines of 3420
//! master clocks) and writes "cycle pc" for every instruction that finishes (the cycle of its last
//! clock; a first line "# first instruction starts at cycle N" says when reset ended), then work
//! RAM, VRAM, CRAM, VSRAM and the frame buffer to DIR as ram.bin, vram.bin, cram.bin, vsram.bin
//! and frame.bin (320x240 big-endian words: bits 8-0 BBBGGGRRR, bits 10-9 the shade). With
//! --wav, the mix (one sample every 144 68000 clocks, the YM2612's rate) goes to a 16-bit stereo
//! WAV file at 53 267 Hz.
//!
//!     necro-vm nes ROM.NES [--frames N] [--dump-frame OUT.PPM] [--ram FILE] [--wav FILE]
//!
//! Runs the NES from power-on until the PPU has begun N frames (default 2), then writes the frame
//! buffer as a PPM (the 2C02's colours from `nes::palette`), the 2 KB of RAM, and the APU's samples
//! (one every 40 CPU cycles) as a 16-bit stereo 44 744 Hz WAV.
//!
//!     necro-vm atari2600 ROM.BIN [--frames N] [--dump-frame OUT.PPM] [--ram FILE] [--wav FILE]
//!
//! Runs the Atari 2600 from power-on until N frames have ended (VSYNC turned off N times; default
//! 2), then writes the frame buffer as a 160x312 PPM (the TIA's colours from `atari2600::palette`),
//! the RIOT's 128 bytes of RAM, and the TIA's samples (one every 38 CPU cycles) as a 16-bit stereo
//! 31 399 Hz WAV.
//!
//!     necro-vm apple2 FILE.BIN [--frames N] [--dump-frame OUT.PPM] [--ram FILE] [--wav FILE]
//!                              [--key TEXT] [--key-frame N] [--rom FILE] [--charrom FILE]
//!
//! Runs the Apple II+ from power-on with the DOS 3.3 binary file in its RAM (the stub ROM jumps to
//! it; or Apple's ROM and character ROM, when given) until N frames are complete (default 2), then
//! writes the picture as a 560x384 PPM (`apple2::render`, each line twice), the 48 KB of RAM, and
//! the speaker's samples (one every 23 CPU cycles) as a 16-bit stereo 44 370 Hz WAV. --key types
//! TEXT's characters (`\n` for RETURN), one every 4 frames from frame N of --key-frame (default 10).
//!
//!     necro-vm c64 FILE.PRG [--frames N] [--dump-frame OUT.PPM] [--ram FILE] [--wav FILE]
//!                           [--kernal FILE] [--basic FILE] [--chargen FILE]
//!
//! Runs the Commodore 64 (PAL) from power-on with the PRG in its RAM (the stub KERNAL jumps to its
//! SYS address or its load address; or Commodore's ROMs, when given) until N frames have ended
//! (default 2), then writes the frame's visible area, 403x284 (`c64::timing::VISIBLE_*`), as a PPM,
//! the 64 KB of RAM, and the SID's samples (one every 22 CPU cycles) as a 16-bit stereo 44 784 Hz
//! WAV.
//!
//!     necro-vm --target sms ROM.SMS [--model sms1|sms2|gg] [--video ntsc|pal] [--region export|japan]
//!                                   [--fm|--no-fm] [--frames N] [--trace FILE] [--dump DIR] [--wav FILE]
//!                                   [--dump-opll-patches FILE] [--input F:N:BITS,...]
//!
//! Runs the Master System or the Game Gear from power on for N frames (default 2; 228 x 262 or
//! 313 T-states) with the options given, the others from the ROM's header (as the debugger's
//! load; --fm or --no-fm for the FM unit; --model gg alone is NTSC without FM, whatever the
//! header), and writes "cycle pc" for every Z80 instruction that finishes, as for the Mega
//! Drive (the first starts at cycle 0), then RAM, cartridge RAM, VRAM, CRAM and the frame buffer
//! to DIR as ram.bin, cartram.bin, vram.bin, cram.bin and frame.bin (342x313 little-endian words:
//! bits 11-0 BBBBGGGGRRRR, bits 13-12 blank, border or active). With --wav, the mix (one sample
//! every 72 T-states) goes to a WAV file at the run's rate, 49 716 Hz NTSC or 49 262 Hz PAL.
//! --dump-opll-patches writes the YM2413's patch table in MAME's 144-byte instrument ROM layout
//! (the 15 instruments then the 3 rhythm patches, 8 bytes each) and runs nothing more if no ROM
//! is given. --input presses buttons: at the start of frame F (0 the first), input N (0 pad 1, 1
//! pad 2, 2 the console's buttons) becomes BITS, a bit a button as `Sms::input` takes them.
//!
//!     necro-vm --target amiga ROM.BIN [--frames N | --cycles N] [--trace FILE] [--dump DIR]
//!
//! Runs the A500 from power-on with ROM.BIN (the stand-in Kickstart with a program in it) for N
//! frames of time (default 2; a frame is 142,102 68000 clocks) or N 68000 clocks, writes "cycle pc"
//! for every instruction that finishes, as for the Mega Drive, then chip RAM and the frame buffer
//! to DIR as chip.bin (512 KB) and frame.bin (800x572 little-endian words, 12-bit RGB: two columns
//! per low-res pixel and two rows per line, from pixel $3C of line $1A) and slots.bin (the owner of
//! every colour clock of the frame, 227 a line, `Owner::code`'s bytes).
//!
//!     necro-vm --target neogeo GAME.NEO [--model aes|mvs] [--region japan|us|europe] [--dips HEX]
//!                                       [--system FILE] [--sm1 FILE] [--sfix FILE] [--lo FILE]
//!                                       [--frames N] [--trace FILE] [--dump DIR] [--picture OUT.PPM]
//!                                       [--wav FILE] [--card FILE] [--input F:N:BITS,...] [--state]
//!
//! Runs the Neo Geo from reset for N frames of time (default 2; a frame is 202,752 68000 clocks)
//! with our system ROM, or the real files given, and writes "cycle pc" for every 68000
//! instruction that finishes, as for the Mega Drive, then work RAM, backup RAM, the memory card, the
//! Z80's RAM, VRAM, both palette banks and the frame buffer (384x264 pixels of 4 bytes,
//! `neogeo::lspc::render`) to DIR as ram.bin, backup.bin, card.bin, z80.bin, vram.bin, palette.bin and
//! frame.bin; --picture writes the 320x224 picture, --wav the sound, a stereo sample every 216
//! clocks (55,944 Hz on the AES, 55,556 Hz on the MVS), --card puts a memory
//! card of 2 KB in, --state prints the machine's state as JSON. --input as the Master System's, a bit a
//! button as `NeoGeo::input` takes them.
//!
//! `--target nes` (or `atari2600`, `apple2`, `c64`) is the same as the machine's subcommand, as
//! `--target genesis`, `--target amiga` and `--target psx` are for theirs.

use necro_vm::amiga::Amiga;
use necro_vm::apple2::Apple2;
use necro_vm::atari2600::timing::{CPU_PER_LINE, LINES_NTSC};
use necro_vm::atari2600::Atari2600;
use necro_vm::c64::C64;
use necro_vm::genesis::timing::{LINES, MCLK_PER_CPU, MCLK_PER_LINE};
use necro_vm::genesis::Genesis;
use necro_vm::neogeo::{self, NeoGeo};
use necro_vm::nes::Nes;
use necro_vm::psx::symbols::Symbols;
use necro_vm::psx::{Bios, Psx};
use necro_vm::sms::timing::audio_rate;
use necro_vm::sms::{Model, Options as SmsOptions, Region, Sms, Video};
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
    const USAGE: &str =
        "usage: necro-vm --target genesis ROM.BIN [--frames N] [--trace FILE] [--dump DIR] [--wav FILE]";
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
    let mut audio = Vec::new();
    while g.cycle() < cycles {
        g.tick(&mut trace);
        if let Some((l, r)) = g.take_sample() {
            audio.extend([l, r]);
        }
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
    if let Some(p) = opt.get("wav") {
        let rate = necro_vm::genesis::sound::SAMPLE_HZ.round() as u32;
        std::fs::write(p, wav(&audio, rate)).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
}

/// The Master System's options: the command line's over the header's (`Options::with_overrides`).
fn sms_options(rom: &[u8], opt: &std::collections::HashMap<String, String>, fm: Option<bool>) -> SmsOptions {
    let model = opt.get("model").map(|m| Model::parse(m).unwrap_or_else(|e| fail(&e)));
    let video = opt.get("video").map(|v| Video::parse(v).unwrap_or_else(|e| fail(&e)));
    let region = opt.get("region").map(|r| Region::parse(r).unwrap_or_else(|e| fail(&e)));
    SmsOptions::from_header(rom).with_overrides(model, video, region, fm)
}

/// --input's list: "F:N:BITS" items, comma-separated, BITS in binary with a 0b prefix or decimal.
fn sms_inputs(s: &str, ports: u32) -> Vec<(u64, u32, u32)> {
    let num = |v: &str| match v.strip_prefix("0b") {
        Some(b) => u32::from_str_radix(b, 2).ok(),
        None => v.parse().ok(),
    };
    s.split(',')
        .map(|item| {
            let f: Vec<&str> = item.split(':').collect();
            match f[..] {
                [frame, port, bits] => (frame.parse().ok(), port.parse().ok().filter(|p| *p < ports), num(bits)),
                _ => (None, None, None),
            }
        })
        .map(|t| match t {
            (Some(f), Some(p), Some(b)) => (f, p, b),
            _ => fail(&format!("--input: expected F:N:BITS items, got '{s}'")),
        })
        .collect()
}

fn sms(args: &[String]) {
    const USAGE: &str = concat!(
        "usage: necro-vm --target sms ROM.SMS [--model sms1|sms2|gg] [--video ntsc|pal] [--region export|japan] ",
        "[--fm|--no-fm] [--frames N] [--trace FILE] [--dump DIR] [--wav FILE] [--dump-opll-patches FILE] ",
        "[--input F:N:BITS,...]"
    );
    // --fm and --no-fm take no value
    let fm = args.iter().rev().find_map(|a| match a.as_str() {
        "--fm" => Some(true),
        "--no-fm" => Some(false),
        _ => None,
    });
    let args: Vec<String> = args.iter().filter(|a| *a != "--fm" && *a != "--no-fm").cloned().collect();
    let (rom, rest) = match args.first() {
        Some(a) if !a.starts_with("--") => (Some(a.clone()), &args[1..]),
        _ => (None, &args[..]),
    };
    let opt = options(rest);
    if let Some(p) = opt.get("dump-opll-patches") {
        let table = necro_vm::chips::ym2413::patches::rom_image();
        std::fs::write(p, table).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    let Some(rom) = rom else {
        if opt.contains_key("dump-opll-patches") {
            return;
        }
        fail(USAGE)
    };
    let rom = std::fs::read(&rom).unwrap_or_else(|e| fail(&format!("{rom}: {e}")));
    let frames: u64 =
        opt.get("frames").map(|c| c.parse().unwrap_or_else(|_| fail("--frames: not a number"))).unwrap_or(2);
    let inputs = opt.get("input").map(|s| sms_inputs(s, 3)).unwrap_or_default();
    let opts = sms_options(&rom, &opt, fm);
    let mut m = Sms::new(&rom, opts).unwrap_or_else(|e| fail(&e));
    m.breakpoints.clear();
    let mut out = opt.get("trace").map(|p| create(p));
    if let Some(out) = out.as_mut() {
        writeln!(out, "# first instruction starts at cycle 0").unwrap();
    }
    let mut trace = Trace::default();
    let cycles = frames * m.frame_ticks();
    let mut audio = Vec::new();
    while m.cycle() < cycles {
        if m.cycle() % m.frame_ticks() == 0 {
            let frame = m.cycle() / m.frame_ticks();
            for &(_, port, bits) in inputs.iter().filter(|i| i.0 == frame) {
                m.input(port, bits);
            }
        }
        m.tick(&mut trace);
        if let Some((l, r)) = m.take_sample() {
            audio.extend([l, r]);
        }
        if let Some(why) = m.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", m.cycle());
            break;
        }
        if let (Some(pc), Some(out)) = (m.retired(), out.as_mut()) {
            writeln!(out, "{} {pc:04X}", m.cycle() - 1).unwrap();
        }
    }
    if let Some(out) = out.as_mut() {
        out.flush().unwrap();
    }
    if let Some(dir) = opt.get("dump") {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("{dir}: {e}")));
        let (s, v) = (&m.sys, &m.sys.vdp);
        for (name, mem) in
            [("ram", &s.ram), ("cartram", &s.cart_ram), ("vram", &v.vram), ("cram", &v.cram), ("frame", &v.frame)]
        {
            let p = std::path::Path::new(dir).join(format!("{name}.bin"));
            std::fs::write(&p, mem.bytes()).unwrap_or_else(|e| fail(&format!("{}: {e}", p.display())));
        }
    }
    if let Some(p) = opt.get("wav") {
        std::fs::write(p, wav(&audio, audio_rate(opts.video))).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
}

fn nes(args: &[String]) {
    const USAGE: &str = "usage: necro-vm nes ROM.NES [--frames N] [--dump-frame OUT.PPM] [--ram FILE] [--wav FILE]";
    let Some(rom) = args.first() else { fail(USAGE) };
    let opt = options(&args[1..]);
    let rom = std::fs::read(rom).unwrap_or_else(|e| fail(&format!("{rom}: {e}")));
    let frames: u64 =
        opt.get("frames").map(|c| c.parse().unwrap_or_else(|_| fail("--frames: not a number"))).unwrap_or(2);
    let mut nes = Nes::new(&rom).unwrap_or_else(|e| fail(&e));
    let mut trace = Trace::default();
    let mut audio = vec![];
    while nes.bus.ppu.frame_count < frames {
        nes.tick(&mut trace);
        if let Some((l, r)) = nes.take_sample() {
            audio.extend([l, r]);
        }
        if let Some(why) = nes.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", nes.cycle());
            break;
        }
    }
    if let Some(p) = opt.get("dump-frame") {
        std::fs::write(p, nes_ppm(nes.bus.ppu.frame.bytes())).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("ram") {
        std::fs::write(p, nes.bus.ram.bytes()).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("wav") {
        let w = wav(&audio, necro_vm::nes::timing::SAMPLE_RATE);
        std::fs::write(p, w).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
}

/// The NES's frame buffer (256x240 little-endian pixels) as a PPM.
fn nes_ppm(fb: &[u8]) -> Vec<u8> {
    let mut out = b"P6 256 240 255\n".to_vec();
    for w in fb.chunks(2) {
        out.extend(necro_vm::nes::palette::rgb(u16::from_le_bytes([w[0], w[1]])));
    }
    out
}

fn atari2600(args: &[String]) {
    const USAGE: &str =
        "usage: necro-vm atari2600 ROM.BIN [--frames N] [--dump-frame OUT.PPM] [--ram FILE] [--wav FILE]";
    let Some(rom) = args.first() else { fail(USAGE) };
    let opt = options(&args[1..]);
    let rom = std::fs::read(rom).unwrap_or_else(|e| fail(&format!("{rom}: {e}")));
    let frames: u64 =
        opt.get("frames").map(|c| c.parse().unwrap_or_else(|_| fail("--frames: not a number"))).unwrap_or(2);
    let mut vcs = Atari2600::new(&rom).unwrap_or_else(|e| fail(&e));
    let mut trace = Trace::default();
    // a program that never ends a frame stops after as many frames' worth of cycles, plus one
    let limit = (frames + 1) * LINES_NTSC * CPU_PER_LINE;
    let mut audio = vec![];
    while vcs.bus.tia.frame_count < frames && vcs.cycle() < limit {
        vcs.tick(&mut trace);
        if let Some((l, r)) = vcs.take_sample() {
            audio.extend([l, r]);
        }
        if let Some(why) = vcs.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", vcs.cycle());
            break;
        }
    }
    if let Some(p) = opt.get("dump-frame") {
        let mut out = b"P6 160 312 255\n".to_vec();
        for &c in vcs.bus.tia.frame.bytes() {
            out.extend(necro_vm::atari2600::palette::rgb(c));
        }
        std::fs::write(p, out).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("ram") {
        std::fs::write(p, vcs.bus.riot.ram.bytes()).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("wav") {
        let w = wav(&audio, necro_vm::atari2600::timing::SAMPLE_RATE);
        std::fs::write(p, w).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
}

fn apple2(args: &[String]) {
    const USAGE: &str = concat!(
        "usage: necro-vm apple2 FILE.BIN [--frames N] [--dump-frame OUT.PPM] [--ram FILE] [--wav FILE] ",
        "[--key TEXT] [--key-frame N] [--rom FILE] [--charrom FILE]"
    );
    let Some(file) = args.first() else { fail(USAGE) };
    let opt = options(&args[1..]);
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    let number = |name: &str, default: u64| {
        opt.get(name).map(|c| c.parse().unwrap_or_else(|_| fail(&format!("--{name}: not a number")))).unwrap_or(default)
    };
    let frames = number("frames", 2);
    let key_frame = number("key-frame", 10);
    let keys: Vec<u8> = opt.get("key").map(|k| k.replace("\\n", "\r").bytes().collect()).unwrap_or_default();
    let rom = opt.get("rom").map(|p| read(p));
    let charrom = opt.get("charrom").map(|p| read(p));
    let mut a2 = Apple2::new(&read(file), rom.as_deref(), charrom.as_deref()).unwrap_or_else(|e| fail(&e));
    let mut trace = Trace::default();
    let mut audio = vec![];
    while a2.bus.video.frame_count < frames {
        let f = a2.bus.video.frame_count;
        a2.tick(&mut trace);
        if let Some((l, r)) = a2.take_sample() {
            audio.extend([l, r]);
        }
        if let Some(why) = a2.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", a2.cycle());
            break;
        }
        let f2 = a2.bus.video.frame_count;
        if f2 != f && f2 >= key_frame && (f2 - key_frame).is_multiple_of(4) {
            if let Some(&k) = keys.get(((f2 - key_frame) / 4) as usize) {
                a2.input(0, k as u32);
            }
        }
    }
    if let Some(p) = opt.get("dump-frame") {
        let rgb = a2.picture();
        let mut out = b"P6 560 384 255\n".to_vec();
        for line in rgb.chunks(560 * 3) {
            out.extend(line);
            out.extend(line);
        }
        std::fs::write(p, out).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("ram") {
        std::fs::write(p, a2.bus.ram.bytes()).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("wav") {
        let w = wav(&audio, necro_vm::apple2::timing::SAMPLE_RATE);
        std::fs::write(p, w).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
}

fn c64(args: &[String]) {
    const USAGE: &str = concat!(
        "usage: necro-vm c64 FILE.PRG [--frames N] [--dump-frame OUT.PPM] [--ram FILE] [--wav FILE] ",
        "[--kernal FILE] [--basic FILE] [--chargen FILE]"
    );
    let Some(file) = args.first() else { fail(USAGE) };
    let opt = options(&args[1..]);
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    let frames: u64 =
        opt.get("frames").map(|c| c.parse().unwrap_or_else(|_| fail("--frames: not a number"))).unwrap_or(2);
    let [kernal, basic, chargen] = ["kernal", "basic", "chargen"].map(|n| opt.get(n).map(|p| read(p)));
    let roms = necro_vm::c64::Roms { kernal: kernal.as_deref(), basic: basic.as_deref(), chargen: chargen.as_deref() };
    let mut m = C64::new(&read(file), roms).unwrap_or_else(|e| fail(&e));
    let mut trace = Trace::default();
    let mut audio = vec![];
    while m.bus.vic.frame_count < frames {
        m.tick(&mut trace);
        if let Some((l, r)) = m.take_sample() {
            audio.extend([l, r]);
        }
        if let Some(why) = m.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", m.cycle());
            break;
        }
    }
    if let Some(p) = opt.get("dump-frame") {
        use necro_vm::c64::timing::{VISIBLE_HEIGHT, VISIBLE_WIDTH};
        let mut out = format!("P6 {VISIBLE_WIDTH} {VISIBLE_HEIGHT} 255\n").into_bytes();
        out.extend(m.picture());
        std::fs::write(p, out).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("ram") {
        std::fs::write(p, m.bus.mem.ram.bytes()).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("wav") {
        let w = wav(&audio, necro_vm::c64::timing::SAMPLE_RATE);
        std::fs::write(p, w).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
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

fn neogeo(args: &[String]) {
    const USAGE: &str = concat!(
        "usage: necro-vm --target neogeo GAME.NEO [--model aes|mvs] [--region japan|us|europe] [--dips HEX] ",
        "[--system FILE] [--sm1 FILE] [--sfix FILE] [--lo FILE] [--frames N] [--trace FILE] [--dump DIR] ",
        "[--picture OUT.PPM] [--wav FILE] [--card FILE] [--input F:N:BITS,...] [--state]"
    );
    let state = args.iter().any(|a| a == "--state");
    let args: Vec<String> = args.iter().filter(|a| *a != "--state").cloned().collect();
    let Some(rom) = args.first().filter(|a| !a.starts_with("--")) else { fail(USAGE) };
    let opt = options(&args[1..]);
    let read = |p: &String| std::fs::read(p).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    let frames: u64 =
        opt.get("frames").map(|c| c.parse().unwrap_or_else(|_| fail("--frames: not a number"))).unwrap_or(2);
    let inputs = opt.get("input").map(|s| sms_inputs(s, 5)).unwrap_or_default();
    let mut opts = neogeo::Options::default();
    if let Some(s) = opt.get("model") {
        opts.model = neogeo::Model::parse(s).unwrap_or_else(|e| fail(&e));
    }
    if let Some(s) = opt.get("region") {
        opts.region = neogeo::Region::parse(s).unwrap_or_else(|e| fail(&e));
    }
    opts.dips = opt.get("dips").map(|s| u8::from_str_radix(s, 16).unwrap_or_else(|_| fail("--dips: not a hex byte")));
    let file = |name: &str| opt.get(name).map(read);
    let roms = neogeo::Roms { system: file("system"), sm1: file("sm1"), sfix: file("sfix"), lo: file("lo") };
    let mut m = NeoGeo::new(&read(rom), opts, roms).unwrap_or_else(|e| fail(&e));
    m.breakpoints.clear();
    if let Some(p) = opt.get("card") {
        let card = read(p);
        if card.len() != neogeo::card::SIZE {
            fail(&format!("{p}: a memory card is {} bytes, not {}", neogeo::card::SIZE, card.len()));
        }
        for (k, v) in card.iter().enumerate() {
            m.input(neogeo::card::INPUT_BYTE, (k as u32) << 8 | *v as u32);
        }
        m.input(neogeo::card::INPUT_CARD, 1);
    }
    let mut out = opt.get("trace").map(|p| create(p));
    let mut trace = Trace::default();
    let mut started = false;
    let mut audio = Vec::new();
    const FRAME: u64 = neogeo::timing::TICKS_PER_FRAME;
    while m.cycle() < frames * FRAME {
        if m.cycle() % FRAME == 0 {
            let frame = m.cycle() / FRAME;
            for &(_, port, bits) in inputs.iter().filter(|i| i.0 == frame) {
                m.input(port, bits);
            }
        }
        m.tick(&mut trace);
        if let Some((l, r)) = m.take_sample() {
            audio.extend([l, r]);
        }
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
    let (s, v) = (&m.sys, &m.sys.lspc);
    if let Some(dir) = opt.get("dump") {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("{dir}: {e}")));
        for (name, mem) in [
            ("ram", &s.ram),
            ("backup", &s.backup),
            ("card", &s.card.mem),
            ("z80", &s.z80.ram),
            ("vram", &v.vram),
            ("palette", &v.palette),
            ("frame", &v.frame_buffer),
        ] {
            let p = std::path::Path::new(dir).join(format!("{name}.bin"));
            std::fs::write(&p, mem.bytes()).unwrap_or_else(|e| fail(&format!("{}: {e}", p.display())));
        }
    }
    if let Some(p) = opt.get("picture") {
        let mut ppm = b"P6 320 224 255\n".to_vec();
        ppm.extend(neogeo::lspc::render::picture(v.frame_buffer.bytes()));
        std::fs::write(p, ppm).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if let Some(p) = opt.get("wav") {
        let rate = neogeo::timing::audio_rate(opts.model);
        std::fs::write(p, wav(&audio, rate)).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
    if state {
        println!("{}", m.state_json(&|_| None));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("c64") {
        return c64(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("apple2") {
        return apple2(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("atari2600") {
        return atari2600(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("nes") {
        return nes(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("--target") {
        match args.get(1).map(String::as_str) {
            Some("genesis") => return genesis(&args[2..]),
            Some("nes") => return nes(&args[2..]),
            Some("atari2600") => return atari2600(&args[2..]),
            Some("apple2") => return apple2(&args[2..]),
            Some("c64") => return c64(&args[2..]),
            Some("sms") => return sms(&args[2..]),
            Some("amiga") => return amiga(&args[2..]),
            Some("neogeo") => return neogeo(&args[2..]),
            Some("psx") => {}
            _ => fail("--target: psx, genesis, sms, neogeo, nes, atari2600, apple2, c64 or amiga"),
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
        std::fs::write(p, wav(&audio, 44_100)).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
}

/// A 16-bit stereo WAV file of interleaved left, right samples at `rate` Hz.
fn wav(samples: &[i16], rate: u32) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend(b"RIFF");
    w.extend((36 + data).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes()); // PCM
    w.extend(2u16.to_le_bytes()); // channels
    w.extend(rate.to_le_bytes());
    w.extend((rate * 4).to_le_bytes()); // bytes a second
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
        let w = wav(&[1, -1, 0x1234, 0], 44_100);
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
        let w = wav(&[], 53_267);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 53_267, "the Mega Drive's rate");
        assert_eq!(u32::from_le_bytes(w[28..32].try_into().unwrap()), 53_267 * 4);
    }
}
