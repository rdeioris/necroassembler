//! The I/O chip: the two pads, the console's buttons, port $3F's TH and TR pins, and the Game
//! Gear's ports $00-$06.
//!
//! **Ports $DC and $DD** (SMS Power's PeripheralPorts page; 0 = pressed or low):
//!
//! | Bit | $DC (port A)      | $DD (port B)                                  |
//! |-----|-------------------|-----------------------------------------------|
//! | 0-3 | pad 1 Up Down Left Right | pad 2 Left Right, button 1 (TL), button 2 (TR) |
//! | 4   | pad 1 button 1 (TL) | Reset: the Master System's button; 1 on the Master System II and the Game Gear, which have none |
//! | 5   | pad 1 button 2 (TR) | CONT, the cartridge slot's pin: 1           |
//! | 6   | pad 2 Up          | port A's TH                                   |
//! | 7   | pad 2 Down        | port B's TH                                   |
//!
//! A standard pad doesn't drive TH: as an input it reads 1 (pulled up). The Game Gear has one pad
//! (pad 1); pad 2's bits read 1 there.
//!
//! **Port $3F** (I/O control, write only): bits 0-3 the directions of port A's TR, port A's TH,
//! port B's TR, port B's TH (1 input, 0 output), bits 4-7 their output levels in the same order.
//! A pin set as an output reads back at its bit of $DC/$DD (TR) or $DD (TH) what was written (the
//! pad's button on a TR output is not seen). On a Japanese console a TH output reads 0 whatever
//! was written: SMS Power's PeripheralPorts says the TH output function "is not present" on the
//! Mark III and the Japanese Master System and bits 7 and 6 of $DD "are always zero" then; Charles
//! MacDonald's smstech notes find the same on a Mega Drive in domestic mode. That is the
//! nationalisation check (SMS Power's RegionDetection): write 1s to both TH outputs, read them back;
//! a mismatch is a Japanese console. A TR output reads back on every console (the Mark III has
//! TR, button 2: only TH is missing).
//!
//! TH going from low to high latches the VDP's H counter (a light gun pulls it; a program can too,
//! through an output). The line is the output level where TH is an output on an export console,
//! high otherwise (the pull-up; a Japanese console's TH output drives nothing), and the latch is
//! taken on its rising edge (`System::latch_h`, the VDP's H latch).
//!
//! **Port $3E bit 2** disables the I/O chip on the Master System: $DC and $DD read $FF (smstech:
//! $FF on the Master System II; the first Master System gives open bus, here $FF too) and the read
//! is `unmapped`.
//!
//! **The Game Gear's ports** (SMS Power's IOPortMapGG and smstech's power-on values):
//! - $00: bit 7 Start (0 = pressed), bit 6 the region (0 Japan, 1 export: RegionDetection), bit 5
//!   the video (0 NTSC, 1 PAL; the Game Gear is NTSC), bits 4-0 0. smstech's power-on value, $C0,
//!   is an export NTSC Game Gear with Start up. Writes are ignored.
//! - $01-$05: the serial port's registers (data, direction, transmit, receive, status), read back
//!   as written, nothing connected; power-on $7F, $FF, $00, $FF, $00 (smstech).
//! - $06: the PSG's stereo register, power-on $FF (every channel to both speakers; smstech). It is
//!   kept here; the PSG takes it when the sound comes (Task 19).
//!
//! **Pause** pulls the Z80's NMI while it is held: the Z80 takes the edge, once per press, at
//! $0066 (smstech). The Game Gear has no NMI; its Start is on port $00.

use super::options::{Model, Options, Region, Video};
use crate::{Component, Reader, Writer};

/// A pad's buttons by bit of `Io::pads`.
pub const BUTTONS: [&str; 6] = ["Up", "Down", "Left", "Right", "1", "2"];

/// The serial registers $01-$05 at power-on.
pub const SERIAL_START: [u8; 5] = [0x7F, 0xFF, 0x00, 0xFF, 0x00];
/// The stereo register $06 at power-on.
pub const STEREO_START: u8 = 0xFF;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Io {
    /// Pads 1 and 2, 1 = pressed: bit 0 Up, 1 Down, 2 Left, 3 Right, 4 button 1, 5 button 2.
    pub pads: [u8; 2],
    /// The console's buttons, 1 = pressed: bit 0 Pause (Start on the Game Gear), bit 1 Reset.
    pub console: u8,
    /// Port $3F as last written.
    pub ctl: u8,
    /// The Game Gear's serial registers $01-$05.
    pub serial: [u8; 5],
    /// The Game Gear's stereo register $06.
    pub stereo: u8,
    /// `pads` and `console` as last put on the `pad` lane.
    seen: [u8; 3],
}

impl Default for Io {
    fn default() -> Io {
        Io::new()
    }
}

/// The pressed buttons of a pad, for the lanes: `Up 1`, or `none`.
pub fn buttons_text(pad: u8) -> String {
    let names: Vec<&str> = (0..6).filter(|b| pad >> b & 1 != 0).map(|b| BUTTONS[b]).collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(" ")
    }
}

impl Io {
    pub fn new() -> Io {
        Io { pads: [0; 2], console: 0, ctl: 0xFF, serial: SERIAL_START, stereo: STEREO_START, seen: [0; 3] }
    }

    /// A pin's output level, if port $3F makes it an output: `pin` 0 port A TR, 1 port A TH,
    /// 2 port B TR, 3 port B TH.
    fn output(&self, pin: u8) -> Option<bool> {
        (self.ctl >> pin & 1 == 0).then_some(self.ctl >> (pin + 4) & 1 != 0)
    }

    /// A TR pin as read: its output level, or the pad's button 2 (`pressed`).
    fn tr(&self, pin: u8, pressed: bool) -> bool {
        self.output(pin).unwrap_or(!pressed)
    }

    /// A TH pin as read: an output's level on an export console, 0 on a Japanese one, the pull-up
    /// as an input.
    fn th_read(&self, pin: u8, opts: &Options) -> bool {
        match self.output(pin) {
            Some(level) => opts.region == Region::Export && level,
            None => true,
        }
    }

    /// The TH lines of ports A and B as the VDP sees them.
    fn th_lines(&self, opts: &Options) -> [bool; 2] {
        [1, 3].map(|pin| match self.output(pin) {
            Some(level) if opts.region == Region::Export => level,
            _ => true,
        })
    }

    /// Pad 2's buttons as the console sees them: none on the Game Gear.
    fn pad2(&self, opts: &Options) -> u8 {
        if opts.model == Model::Gg {
            0
        } else {
            self.pads[1]
        }
    }

    /// Port $DC: pad 1, pad 2's Up and Down, port A's TR.
    pub fn read_a(&self, opts: &Options) -> u8 {
        let (p1, p2) = (self.pads[0], self.pad2(opts));
        let mut v = !p1 & 0x1F | !p2 << 6 & 0xC0;
        if self.tr(0, p1 & 0x20 != 0) {
            v |= 0x20;
        }
        v
    }

    /// Port $DD: pad 2's Left, Right and buttons, port B's TR, Reset, CONT, the TH pins.
    pub fn read_b(&self, opts: &Options) -> u8 {
        let p2 = self.pad2(opts);
        let mut v = !p2 >> 2 & 0x07 | 0x20;
        if self.tr(2, p2 & 0x20 != 0) {
            v |= 0x08;
        }
        if opts.model != Model::Sms1 || self.console & 2 == 0 {
            v |= 0x10;
        }
        if self.th_read(1, opts) {
            v |= 0x40;
        }
        if self.th_read(3, opts) {
            v |= 0x80;
        }
        v
    }

    /// The Game Gear's port $00: Start, the region, the video.
    pub fn read_gg_start(&self, opts: &Options) -> u8 {
        let mut v = 0;
        if self.console & 1 == 0 {
            v |= 0x80;
        }
        if opts.region == Region::Export {
            v |= 0x40;
        }
        if opts.video == Video::Pal {
            v |= 0x20;
        }
        v
    }

    /// A write to port $3F. Returns whether a TH line rose (the H counter latches).
    pub fn write_ctl(&mut self, v: u8, opts: &Options) -> bool {
        let before = self.th_lines(opts);
        self.ctl = v;
        let after = self.th_lines(opts);
        before.iter().zip(after).any(|(b, a)| !b && a)
    }

    /// The Pause button pulls NMI (not on the Game Gear).
    pub fn nmi(&self, opts: &Options) -> bool {
        opts.model != Model::Gg && self.console & 1 != 0
    }

    /// An input change: port 0 pad 1, 1 pad 2 (bits 0 Up, 1 Down, 2 Left, 3 Right, 4 button 1,
    /// 5 button 2), 2 the console (bit 0 Pause, Start on the Game Gear; bit 1 Reset). 1 = pressed.
    pub fn input(&mut self, port: u32, value: u32) {
        match port {
            0 | 1 => self.pads[port as usize] = value as u8 & 0x3F,
            2 => self.console = value as u8 & 0x03,
            _ => {}
        }
    }

    /// What changed since the `pad` lane last showed it, as its texts, and whether Pause was
    /// pressed (the NMI's edge).
    pub fn changes(&mut self, opts: &Options) -> (Vec<String>, bool) {
        let now = [self.pads[0], self.pads[1], self.console];
        let mut texts = vec![];
        for n in 0..2 {
            if now[n] != self.seen[n] {
                texts.push(format!("pad {} buttons held: {}", n + 1, buttons_text(now[n])));
            }
        }
        let (was, is) = (self.seen[2], now[2]);
        let first = if opts.model == Model::Gg { "Start" } else { "Pause" };
        // only the first Master System has a Reset button: on the others bit 1 does nothing
        let reset = if opts.model == Model::Sms1 { 2 } else { 0 };
        for (bit, name) in [(1, first), (reset, "Reset")] {
            if (was ^ is) & bit != 0 {
                texts.push(format!("{name} {}", if is & bit != 0 { "pressed" } else { "released" }));
            }
        }
        self.seen = now;
        (texts, opts.model != Model::Gg && is & !was & 1 != 0)
    }

    /// Port $3F's value decoded: `port A: TR in, TH out high; port B: TR in, TH in`.
    pub fn ctl_text(v: u8) -> String {
        let pin = |n: u8, name: &str| {
            if v >> n & 1 != 0 {
                format!("{name} in")
            } else {
                format!("{name} out {}", if v >> (n + 4) & 1 != 0 { "high" } else { "low" })
            }
        };
        format!("port A: {}, {}; port B: {}, {}", pin(0, "TR"), pin(1, "TH"), pin(2, "TR"), pin(3, "TH"))
    }

    /// A read of $DC (`b` false) or $DD (`b` true) decoded: what reads as pressed or low.
    pub fn read_text(b: bool, v: u8) -> String {
        let low = |bit: u8| v >> bit & 1 == 0;
        let mut parts = vec![];
        if !b {
            let p1: Vec<&str> = (0..6).filter(|&k| low(k)).map(|k| BUTTONS[k as usize]).collect();
            let p2: Vec<&str> = (6..8).filter(|&k| low(k)).map(|k| BUTTONS[k as usize - 6]).collect();
            parts.push(format!("pad 1: {}", if p1.is_empty() { "none".into() } else { p1.join(" ") }));
            parts.push(format!("pad 2: {}", if p2.is_empty() { "none".into() } else { p2.join(" ") }));
        } else {
            let p2: Vec<&str> = (0..4).filter(|&k| low(k)).map(|k| BUTTONS[k as usize + 2]).collect();
            parts.push(format!("pad 2: {}", if p2.is_empty() { "none".into() } else { p2.join(" ") }));
            if low(4) {
                parts.push("Reset".into());
            }
            parts.push(format!(
                "TH A {}, TH B {}",
                if low(6) { "low" } else { "high" },
                if low(7) { "low" } else { "high" }
            ));
        }
        parts.join("; ")
    }
}

impl Component for Io {
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.pads);
        w.u8(self.console);
        w.u8(self.ctl);
        w.bytes(&self.serial);
        w.u8(self.stereo);
        w.bytes(&self.seen);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.pads.copy_from_slice(r.bytes());
        self.console = r.u8();
        self.ctl = r.u8();
        self.serial.copy_from_slice(r.bytes());
        self.stereo = r.u8();
        self.seen.copy_from_slice(r.bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(model: Model, region: Region) -> Options {
        Options { model, video: Video::Ntsc, region, fm: false }
    }

    const SMS1: Options = Options { model: Model::Sms1, video: Video::Ntsc, region: Region::Export, fm: false };

    #[test]
    fn nothing_pressed_reads_all_ones() {
        let io = Io::new();
        for model in Model::ALL {
            for region in [Region::Export, Region::Japan] {
                let o = opts(model, region);
                assert_eq!((io.read_a(&o), io.read_b(&o)), (0xFF, 0xFF), "{o:?}");
            }
        }
    }

    #[test]
    fn the_pads_bits_are_active_low_and_pad_2_is_split() {
        let mut io = Io::new();
        io.input(0, 0b01_0001); // Up, button 1
        io.input(1, 0b10_1010); // Down, Right, button 2
        let o = opts(Model::Sms2, Region::Export);
        assert_eq!(io.read_a(&o), 0b0110_1110, "pad 2's Down in bit 7");
        assert_eq!(io.read_b(&o), 0b1111_0101, "pad 2's Right and button 2 in bits 1 and 3");
        io.input(0, 0xFF);
        assert_eq!(io.pads[0], 0x3F, "six buttons");
        assert_eq!(io.read_a(&o) & 0x3F, 0);
    }

    #[test]
    fn the_game_gear_has_no_pad_2() {
        let mut io = Io::new();
        io.input(0, 0b10_0000);
        io.input(1, 0x3F);
        let o = opts(Model::Gg, Region::Export);
        assert_eq!((io.read_a(&o), io.read_b(&o)), (0xDF, 0xFF));
    }

    #[test]
    fn reset_is_on_dd_bit_4_on_the_first_master_system_only() {
        let mut io = Io::new();
        io.input(2, 2);
        assert_eq!(io.read_b(&SMS1), 0xEF);
        assert_eq!(io.read_b(&opts(Model::Sms2, Region::Export)), 0xFF, "no Reset button");
        assert_eq!(io.read_b(&opts(Model::Gg, Region::Export)), 0xFF);
    }

    #[test]
    fn th_outputs_read_back_on_an_export_console_and_zero_on_a_japanese_one() {
        let mut io = Io::new();
        let (ex, jp) = (opts(Model::Sms2, Region::Export), opts(Model::Sms1, Region::Japan));
        io.write_ctl(0xF5, &ex); // both TH out high, TR in
        assert_eq!((io.read_b(&ex) & 0xC0, io.read_b(&jp) & 0xC0), (0xC0, 0x00));
        io.write_ctl(0x55, &ex); // both TH out low
        assert_eq!((io.read_b(&ex) & 0xC0, io.read_b(&jp) & 0xC0), (0x00, 0x00));
        io.write_ctl(0xD7, &ex); // port A's TH an input, port B's out high
        assert_eq!((io.read_b(&ex) & 0xC0, io.read_b(&jp) & 0xC0), (0xC0, 0x40));
        io.write_ctl(0xFF, &ex);
        assert_eq!((io.read_b(&ex), io.read_b(&jp)), (0xFF, 0xFF));
    }

    #[test]
    fn tr_outputs_read_back_over_the_buttons() {
        let mut io = Io::new();
        io.input(0, 0x20);
        io.input(1, 0x20);
        let o = opts(Model::Sms1, Region::Japan);
        assert_eq!((io.read_a(&o) & 0x20, io.read_b(&o) & 0x08), (0, 0), "button 2 pressed");
        io.write_ctl(0b0101_1010, &o); // both TR out high
        assert_eq!((io.read_a(&o) & 0x20, io.read_b(&o) & 0x08), (0x20, 0x08));
        io.write_ctl(0b0000_1010, &o); // both TR out low
        io.input(0, 0);
        assert_eq!((io.read_a(&o) & 0x20, io.read_b(&o) & 0x08), (0, 0));
    }

    #[test]
    fn th_rising_latches_the_h_counter_on_an_export_console() {
        let mut io = Io::new();
        let ex = opts(Model::Sms2, Region::Export);
        assert!(!io.write_ctl(0xF5, &ex), "inputs (high) to outputs high: no edge");
        assert!(!io.write_ctl(0x55, &ex), "falling");
        assert!(io.write_ctl(0x75, &ex), "port A's TH back high");
        io.write_ctl(0x55, &ex);
        assert!(io.write_ctl(0xFF, &ex), "an output low turned input: the pull-up raises it");
        let jp = opts(Model::Sms1, Region::Japan);
        io.write_ctl(0x55, &jp);
        assert!(!io.write_ctl(0xF5, &jp), "a Japanese console's TH output drives nothing");
    }

    #[test]
    fn the_game_gears_port_00() {
        let mut io = Io::new();
        assert_eq!(io.read_gg_start(&opts(Model::Gg, Region::Export)), 0xC0, "smstech's power-on value");
        assert_eq!(io.read_gg_start(&opts(Model::Gg, Region::Japan)), 0x80);
        io.input(2, 1);
        assert_eq!(io.read_gg_start(&opts(Model::Gg, Region::Export)), 0x40, "Start pressed");
        let pal = Options { video: Video::Pal, ..opts(Model::Gg, Region::Export) };
        assert_eq!(io.read_gg_start(&pal), 0x60, "bit 5 PAL (a Game Gear is never PAL here)");
    }

    #[test]
    fn pause_pulls_nmi_except_on_the_game_gear() {
        let mut io = Io::new();
        io.input(2, 1);
        assert!(io.nmi(&SMS1) && io.nmi(&opts(Model::Sms2, Region::Japan)));
        assert!(!io.nmi(&opts(Model::Gg, Region::Export)));
        io.input(2, 2);
        assert!(!io.nmi(&SMS1), "Reset isn't Pause");
    }

    #[test]
    fn changes_are_told_once() {
        let mut io = Io::new();
        assert_eq!(io.changes(&SMS1), (vec![], false));
        io.input(0, 0x11);
        io.input(2, 3);
        assert_eq!(
            io.changes(&SMS1),
            (vec!["pad 1 buttons held: Up 1".to_string(), "Pause pressed".into(), "Reset pressed".into()], true)
        );
        assert_eq!(io.changes(&SMS1), (vec![], false));
        io.input(2, 0);
        assert_eq!(io.changes(&SMS1), (vec!["Pause released".to_string(), "Reset released".into()], false));
        io.input(2, 1);
        assert_eq!(io.changes(&opts(Model::Gg, Region::Export)), (vec!["Start pressed".to_string()], false));
    }

    #[test]
    fn reset_is_told_only_on_the_first_master_system() {
        for (model, first) in [(Model::Sms2, "Pause"), (Model::Gg, "Start")] {
            let o = opts(model, Region::Export);
            let mut io = Io::new();
            io.input(2, 2);
            assert_eq!(io.changes(&o), (vec![], false), "{model:?} has no Reset");
            io.input(2, 3);
            assert_eq!(io.changes(&o), (vec![format!("{first} pressed")], model != Model::Gg), "{model:?}");
            io.input(2, 0);
            assert_eq!(io.changes(&o), (vec![format!("{first} released")], false), "{model:?}");
        }
    }

    #[test]
    fn texts() {
        assert_eq!(Io::ctl_text(0xFF), "port A: TR in, TH in; port B: TR in, TH in");
        assert_eq!(Io::ctl_text(0xF5), "port A: TR in, TH out high; port B: TR in, TH out high");
        assert_eq!(Io::ctl_text(0x0A), "port A: TR out low, TH in; port B: TR out low, TH in");
        assert_eq!(Io::read_text(false, 0b0110_1110), "pad 1: Up 1; pad 2: Down");
        assert_eq!(Io::read_text(true, 0b0110_0101), "pad 2: Right 2; Reset; TH A high, TH B low");
        assert_eq!(Io::read_text(true, 0xFF), "pad 2: none; TH A high, TH B high");
    }

    #[test]
    fn save_and_restore() {
        let mut a = Io::new();
        a.input(0, 5);
        a.input(1, 6);
        a.input(2, 1);
        a.changes(&SMS1);
        a.input(0, 7);
        (a.ctl, a.serial, a.stereo) = (0x55, [1, 2, 3, 4, 5], 0x0F);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Io::new();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!(a, b);
    }
}
