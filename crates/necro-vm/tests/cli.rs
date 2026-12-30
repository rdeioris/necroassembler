//! The necro-vm command: an instruction trace from the entry point, and the memories dumped.

mod common;

use std::process::Command;

#[test]
fn traces_from_the_entry_and_dumps_ram() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("cpu.exe");
    std::fs::write(&exe, common::assemble("tests/vm/psx/cpu.s")).unwrap();
    let (trace, ram) = (dir.join("trace.txt"), dir.join("ram.bin"));
    let out = Command::new(env!("CARGO_BIN_EXE_necro-vm"))
        .args([
            "trace",
            exe.to_str().unwrap(),
            "--cycles",
            "300000",
            "--out",
            trace.to_str().unwrap(),
            "--ram",
            ram.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = std::fs::read_to_string(&trace).unwrap();
    let first = text.lines().next().unwrap();
    let (cycle, pc) = first.split_once(' ').unwrap();
    assert!(cycle.parse::<u64>().is_ok());
    assert_eq!(pc, "80010000", "the trace starts at the entry point");
    let ram = std::fs::read(&ram).unwrap();
    assert_eq!(ram.len(), 2 << 20);
    let r = common::RESULT;
    assert_eq!(u32::from_le_bytes(ram[r..r + 4].try_into().unwrap()), common::PASS);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn genesis_traces_from_reset_and_dumps_the_memories() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-genesis-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("cpu.bin");
    std::fs::write(&rom, common::assemble_for("genesis", "tests/vm/genesis/cpu.s")).unwrap();
    let (trace, dump) = (dir.join("pcs.txt"), dir.join("dump"));
    let out = Command::new(env!("CARGO_BIN_EXE_necro-vm"))
        .args(["--target", "genesis", rom.to_str().unwrap(), "--frames", "2"])
        .args(["--trace", trace.to_str().unwrap(), "--dump", dump.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = std::fs::read_to_string(&trace).unwrap();
    let mut lines = text.lines();
    let start = lines.next().unwrap().strip_prefix("# first instruction starts at cycle ").unwrap();
    let (cycle, pc) = lines.next().unwrap().split_once(' ').unwrap();
    assert!(start.parse::<u64>().unwrap() < cycle.parse::<u64>().unwrap(), "it starts before it finishes");
    assert!(cycle.parse::<u64>().is_ok());
    let rom = std::fs::read(&rom).unwrap();
    assert_eq!(u32::from_str_radix(pc, 16).unwrap(), u32::from_be_bytes(rom[4..8].try_into().unwrap()), "reset's PC");
    let size = |n: &str| std::fs::metadata(dump.join(n)).unwrap().len();
    assert_eq!(
        [size("ram.bin"), size("vram.bin"), size("cram.bin"), size("vsram.bin"), size("frame.bin")],
        [65536, 65536, 128, 80, 320 * 240 * 2]
    );
    let ram = std::fs::read(dump.join("ram.bin")).unwrap();
    assert_eq!(u16::from_be_bytes([ram[0], ram[1]]) as u32, common::PASS);
    std::fs::remove_dir_all(&dir).ok();
}

/// `--target nes` (and the other 6502 machines) runs the machine's subcommand; an unknown target
/// names them all.
#[test]
fn the_6502_machines_answer_to_target_too() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-6502-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("c64.prg");
    std::fs::write(&rom, common::assemble_for("c64", "examples/c64/text.s")).unwrap();
    let ram = dir.join("ram.bin");
    let out = Command::new(env!("CARGO_BIN_EXE_necro-vm"))
        .args(["--target", "c64", rom.to_str().unwrap(), "--frames", "1", "--ram", ram.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::metadata(&ram).unwrap().len(), 65536, "the C64's RAM");
    let out = Command::new(env!("CARGO_BIN_EXE_necro-vm")).args(["--target", "snes", "x"]).output().unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("psx, genesis, sms, neogeo, nes, atari2600, apple2, c64 or amiga"), "{err}");
}

/// necro-vm `args` (after `--target sms`): its output.
fn sms(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_necro-vm")).args(["--target", "sms"]).args(args).output().unwrap()
}

#[test]
fn sms_traces_from_power_on_dumps_the_memories_and_records_the_audio() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-sms-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("fm.sms");
    std::fs::write(&rom, common::assemble_for("sms", "tests/vm/sms/fm.s")).unwrap();
    let (trace, dump, wav) = (dir.join("pcs.txt"), dir.join("dump"), dir.join("fm.wav"));
    let p = |p: &std::path::Path| p.to_str().unwrap().to_string();
    for (opts, found, rate, frame) in [
        (vec!["--model", "sms1", "--region", "japan", "--fm"], 1, 49_716, 59_736u64),
        (vec!["--video", "pal"], 0, 49_262, 71_364),
    ] {
        let out = sms(&[&[p(&rom).as_str()][..], &opts, &["--frames", "3", "--trace", &p(&trace)]].concat());
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let out =
            sms(&[&[p(&rom).as_str()][..], &opts, &["--frames", "3", "--dump", &p(&dump), "--wav", &p(&wav)]].concat());
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = std::fs::read_to_string(&trace).unwrap();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("# first instruction starts at cycle 0"));
        let (cycle, pc) = lines.next().unwrap().split_once(' ').unwrap();
        assert_eq!((cycle, pc), ("3", "0000"), "DI, four T-states, from power on");
        let last: u64 = text.lines().last().unwrap().split_once(' ').unwrap().0.parse().unwrap();
        assert!(last < 3 * frame && last > 3 * frame - 100, "{last}: three frames of {frame}");
        let size = |n: &str| std::fs::metadata(dump.join(n)).unwrap().len();
        assert_eq!(
            [size("ram.bin"), size("cartram.bin"), size("vram.bin"), size("cram.bin"), size("frame.bin")],
            [8192, 32768, 16384, 32, 342 * 313 * 2]
        );
        let ram = std::fs::read(dump.join("ram.bin")).unwrap();
        assert_eq!(u16::from_le_bytes([ram[0], ram[1]]) as u32, common::PASS, "{opts:?}");
        assert_eq!(ram[2], found, "the FM unit found: {opts:?}");
        let w = std::fs::read(&wav).unwrap();
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), rate, "{opts:?}");
        assert_eq!(w.len() as u64 - 44, 3 * frame / 72 * 4, "a sample every 72 T-states");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sms_refuses_what_the_game_gear_cannot_be_and_dumps_the_opll_patches() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-sms-opts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("gg.sms");
    std::fs::write(&rom, common::assemble_for("sms", "tests/vm/sms/gg.s")).unwrap();
    let rom = rom.to_str().unwrap();
    let out = sms(&[rom, "--model", "gg", "--video", "pal"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("the Game Gear has no PAL model"));
    let out = sms(&[rom, "--model", "gg", "--fm"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("the Game Gear has no FM sound unit"));
    let out = sms(&[rom, "--model", "sms3"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown model 'sms3'"));
    // a Japanese Master System's header (code 3, FM on) runs on the Game Gear without FM when
    // only the model is given, and is still refused with --fm
    let japan = dir.join("fm.sms");
    std::fs::write(&japan, common::assemble_for("sms", "examples/sms/fm.s")).unwrap();
    let japan = japan.to_str().unwrap();
    let out = sms(&[japan, "--model", "gg", "--frames", "1"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = sms(&[japan, "--model", "gg", "--fm", "--frames", "1"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("the Game Gear has no FM sound unit"));
    let patches = dir.join("ym2413_instruments.bin");
    let out = sms(&["--dump-opll-patches", patches.to_str().unwrap()]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let table = std::fs::read(&patches).unwrap();
    assert_eq!(table, necro_vm::chips::ym2413::patches::rom_image(), "the 15 instruments and 3 rhythm patches");
    assert_eq!(table.len(), 144);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sms_presses_the_buttons_input_lists_on_their_frames() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-sms-input-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("pause.sms");
    std::fs::write(&rom, common::assemble_for("sms", "tests/vm/sms/pause.s")).unwrap();
    let (rom, dump) = (rom.to_str().unwrap().to_string(), dir.join("dump"));
    // as sms_programs.rs's pause test: Pause held over frames 2-4 and 7-9, an NMI each press
    let args = ["--model", "sms2", "--frames", "12", "--input", "2:2:1,5:2:0,7:2:0b1,10:2:0", "--dump"];
    let out = sms(&[&[rom.as_str()][..], &args, &[dump.to_str().unwrap()]].concat());
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let ram = std::fs::read(dump.join("ram.bin")).unwrap();
    assert_eq!((ram[0], ram[1], ram[2]), (0x0D, 0x60, 2), "passed, two NMIs");
    for bad in ["2:3:1", "2:2", "x:2:1", "2:2:0b2"] {
        let out = sms(&[rom.as_str(), "--input", bad]);
        assert!(String::from_utf8_lossy(&out.stderr).contains("--input: expected F:N:BITS"), "{bad}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
