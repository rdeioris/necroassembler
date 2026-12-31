//! The pads, and on the MVS the cabinet's coins and buttons and the DIP switches, with the registers around
//! them. Every input reads 0 while pressed.
//!
//! The AES has neither the switches' nor the coins' chip (NEO-F0): those registers read $FF there. ESTIMATE:
//! nothing says what its bus gives.

use super::options::{Model, Options};
use crate::{Component, Lane, Reader, Trace, Writer};

/// A pad's buttons by bit: the ones REG_P1CNT and REG_P2CNT give, then the ones in REG_STATUS_B.
pub const BUTTONS: [&str; 10] = ["Up", "Down", "Left", "Right", "A", "B", "C", "D", "Start", "Select"];
const START: u16 = 1 << 8;
const SELECT: u16 = 1 << 9;
/// The cabinet's, by bit of input port 2.
pub const CABINET: [&str; 6] = ["Coin 1", "Coin 2", "Coin 3", "Coin 4", "Service", "Test"];

#[derive(Clone, Default)]
pub struct Io {
    /// 1 = pressed, by bit of `BUTTONS`.
    pub pads: [u16; 2],
    /// By bit of `CABINET`; the MVS's.
    pub cabinet: u8,
    /// The inputs the `pad` lane showed last.
    seen: ([u16; 2], u8),
    /// REG_POUTPUT: the pads' output pins.
    pub outputs: u8,
    pub card_bank: u8,
    pub slot: u8,
    /// REG_LEDLATCHES and REG_LEDDATA, and what the credits' two displays and the marquee took.
    pub led_latches: u8,
    pub led_data: u8,
    pub leds: [u8; 3],
    /// The coin counters and lockouts on: bit 0 and 1 the counters, 2 and 3 the lockouts.
    pub coin_outputs: u8,
}

fn pressed(names: &[&str], bits: u16) -> String {
    let on: Vec<&str> = names.iter().enumerate().filter(|(b, _)| bits >> b & 1 != 0).map(|(_, n)| *n).collect();
    if on.is_empty() {
        "nothing".into()
    } else {
        on.join(" ")
    }
}

impl Io {
    /// An input port's buttons: 0 and 1 the pads, 2 the cabinet.
    pub fn input(&mut self, port: u32, value: u32, opts: &Options) {
        match port {
            0 | 1 => self.pads[port as usize] = value as u16 & 0x3FF,
            2 if opts.model == Model::Mvs => self.cabinet = value as u8 & 0x3F,
            _ => {}
        }
    }

    /// Puts the inputs that changed on the `pad` lane (`input` has no trace).
    pub fn trace_inputs(&mut self, trace: &mut Trace, cycle: u64) {
        let now = (self.pads, self.cabinet);
        if now == self.seen {
            return;
        }
        for p in 0..2 {
            if self.pads[p] != self.seen.0[p] {
                let v = self.pads[p];
                trace.point(Lane::Pad, cycle, "buttons", || format!("pad {}: {}", p + 1, pressed(&BUTTONS, v)));
            }
        }
        if self.cabinet != self.seen.1 {
            let v = self.cabinet as u16;
            trace.point(Lane::Pad, cycle, "buttons", || format!("cabinet: {}", pressed(&CABINET, v)));
        }
        self.seen = now;
    }

    /// REG_P1CNT or REG_P2CNT.
    pub fn pad(&self, p: usize) -> u8 {
        !(self.pads[p] as u8)
    }

    /// REG_DIPSW.
    pub fn dips(&self, opts: &Options) -> u8 {
        !opts.dips.unwrap_or(0)
    }

    /// REG_SYSTYPE: the test button in bit 7 and 0 in bit 6, a board of one or two slots.
    pub fn system_type(&self, opts: &Options) -> u8 {
        match opts.model {
            Model::Aes => 0xFF,
            Model::Mvs => 0x3F | (!self.cabinet & 0x20) << 2,
        }
    }

    /// REG_STATUS_A without the clock chip's bits 7 and 6.
    pub fn status_a(&self, opts: &Options) -> u8 {
        if opts.model == Model::Aes {
            return 0x3F;
        }
        // coins 1 and 2 in bits 0 and 1, the service button 2, coins 3 and 4 in 3 and 4. A lockout that is on
        // rejects its coin (which way round no document says: MAME's REG_SETCL1 and 2 do)
        let c = self.cabinet & !(self.coin_outputs >> 2 & 3);
        !(c & 3 | (c >> 4 & 1) << 2 | (c & 0xC) << 1) & 0x3F
    }

    /// REG_STATUS_B: the model, the card's two states (`card`, bits 6-4) and the start and select buttons.
    pub fn status_b(&self, opts: &Options, card: u8) -> u8 {
        let buttons = |p: u16| (p & START != 0) as u8 | ((p & SELECT != 0) as u8) << 1;
        let down = buttons(self.pads[0]) | buttons(self.pads[1]) << 2;
        ((opts.model == Model::Mvs) as u8) << 7 | card & 0x70 | !down & 0xF
    }

    /// A byte written at an odd address of $380001-$39FFFF: what it did, for the `system` lane.
    pub fn write(&mut self, addr: u32, v: u8, opts: &Options) -> Option<String> {
        let mvs = opts.model == Model::Mvs;
        Some(match addr & 0xF0 {
            0x00 | 0x80 => {
                self.outputs = v & 0x3F;
                format!("REG_POUTPUT = ${v:02X}: pad 1's pins {}, pad 2's {}", v & 7, v >> 3 & 7)
            }
            0x10 | 0x90 => {
                self.card_bank = v & 7;
                format!("REG_CRDBANK = {}", v & 7)
            }
            0x20 if mvs => {
                self.slot = v & 7;
                format!("REG_SLOT = {}", v & 7)
            }
            0x30 if mvs => {
                let fell = self.led_latches & !v;
                self.led_latches = v;
                let mut took = vec![];
                for (bit, (k, name)) in
                    [(3, "the marquee"), (4, "player 1's credits"), (5, "player 2's credits")].into_iter().enumerate()
                {
                    if fell >> k & 1 != 0 {
                        self.leds[bit] = self.led_data;
                        took.push(format!("{name} took ${:02X}", self.led_data));
                    }
                }
                if took.is_empty() {
                    return None;
                }
                took.join(", ")
            }
            0x40 if mvs => {
                self.led_data = v;
                format!("REG_LEDDATA = ${v:02X}")
            }
            0x60 | 0xE0 if mvs => {
                let line = (addr >> 1 & 3) as u8;
                let on = addr & 0x80 != 0;
                self.coin_outputs = self.coin_outputs & !(1 << line) | (on as u8) << line;
                let what = ["coin counter 1", "coin counter 2", "coin lockout 1", "coin lockout 2"][line as usize];
                format!("{what} {}", if on { "on" } else { "off" })
            }
            _ => return None,
        })
    }
}

impl Component for Io {
    fn save(&self, w: &mut Writer) {
        for v in [self.pads[0], self.pads[1], self.seen.0[0], self.seen.0[1]] {
            w.u16(v);
        }
        for v in [
            self.cabinet,
            self.seen.1,
            self.outputs,
            self.card_bank,
            self.slot,
            self.led_latches,
            self.led_data,
            self.leds[0],
            self.leds[1],
            self.leds[2],
            self.coin_outputs,
        ] {
            w.u8(v);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        self.pads = [r.u16(), r.u16()];
        self.seen.0 = [r.u16(), r.u16()];
        for v in [
            &mut self.cabinet,
            &mut self.seen.1,
            &mut self.outputs,
            &mut self.card_bank,
            &mut self.slot,
            &mut self.led_latches,
            &mut self.led_data,
        ] {
            *v = r.u8();
        }
        self.leds = [r.u8(), r.u8(), r.u8()];
        self.coin_outputs = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MVS: Options = Options { model: Model::Mvs, region: super::super::Region::Us, dips: Some(0x41) };

    #[test]
    fn pressed_buttons_read_0() {
        let aes = Options::default();
        let mut io = Io::default();
        assert_eq!((io.pad(0), io.pad(1), io.status_b(&aes, 0)), (0xFF, 0xFF, 0x0F));
        io.input(0, 0x001 | 0x010 | 0x100, &aes);
        io.input(1, 0x080 | 0x200, &aes);
        assert_eq!((io.pad(0), io.pad(1)), (0xEE, 0x7F));
        assert_eq!(io.status_b(&aes, 0x70), 0x70 | 0b0110, "start 1 and select 2");
        assert_eq!(io.status_b(&MVS, 0) & 0x80, 0x80);
    }

    #[test]
    fn the_cabinet_is_the_mvss() {
        let aes = Options::default();
        let mut io = Io::default();
        io.input(2, 0x3F, &aes);
        assert_eq!((io.cabinet, io.status_a(&aes), io.dips(&aes), io.system_type(&aes)), (0, 0x3F, 0xFF, 0xFF));
        for (bit, reads) in [(0, 0x3E), (1, 0x3D), (2, 0x37), (3, 0x2F), (4, 0x3B)] {
            io.input(2, 1 << bit, &MVS);
            assert_eq!(io.status_a(&MVS), reads, "{}", CABINET[bit]);
            assert_eq!(io.system_type(&MVS), 0xBF);
        }
        io.input(2, 0x20, &MVS);
        assert_eq!((io.system_type(&MVS), io.status_a(&MVS)), (0x3F, 0x3F));
        assert_eq!(io.dips(&MVS), !0x41);
    }

    #[test]
    fn the_outputs_are_kept() {
        let mut io = Io::default();
        io.write(0x38_0001, 0x2A, &MVS);
        io.write(0x38_0041, 0x99, &MVS);
        io.write(0x38_0031, 0x38, &MVS);
        assert_eq!(io.write(0x38_0031, 0x28, &MVS).unwrap(), "player 1's credits took $99");
        assert_eq!((io.outputs, io.leds), (0x2A, [0, 0x99, 0]));
        io.write(0x38_00E3, 0, &MVS);
        io.write(0x38_00E5, 0, &MVS);
        assert_eq!(io.coin_outputs, 0b0110);
        io.write(0x38_0063, 0, &MVS);
        assert_eq!(io.coin_outputs, 0b0100);
        io.input(2, 0b11, &MVS);
        assert_eq!(io.status_a(&MVS), 0x3D, "coin 1 is locked out");
        assert_eq!(io.write(0x38_0041, 1, &Options::default()), None, "the AES has no LEDs");
    }
}
