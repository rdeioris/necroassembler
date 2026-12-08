//! SIO0, the pad and memory card port (1F801040h-4Fh), with a digital pad in port 1 and nothing in
//! port 2. A byte written to JOY_DATA is "sent" in 8 bit times (JOY_BAUD cycles each, ESTIMATE),
//! and the byte the device sends back at the same time arrives when it is done: FFh from an empty
//! port. JOY_STAT: bit 0 ready to send, 1 a byte received, 2 sending finished, 7 /ACK low, 9
//! interrupt. JOY_CTRL: bit 1 selects the port (/JOY low), 4 acknowledges, 6 resets, 12 enables
//! the /ACK interrupt, 13 picks port 2. SIO1 (1F801050h-5Fh) reads 0.
//!
//! The digital pad (ID 41h) answers 01h, 42h, 00h, 00h, 00h with FFh, 41h, 5Ah and its buttons, low
//! byte first, 0 = pressed. After each byte but the last it pulls /ACK (PAD_ACK_DELAY after the
//! byte, for PAD_ACK_LEN cycles), which sets JOY_STAT bit 9 and raises IRQ 7 when JOY_CTRL bit 12
//! allows it. Deselecting the port starts the exchange over. The buttons come from the timeline's
//! input 0 (`Psx::input`), 1 = pressed, so a run replays the same presses.

use super::irq::{self, Irq};
use super::timing::{PAD_ACK_DELAY, PAD_ACK_LEN};
use crate::{Component, Lane, Reader, Trace, Writer};

/// The 16 buttons, bit 0 first.
pub const BUTTONS: [&str; 16] = [
    "Select", "L3", "R3", "Start", "Up", "Right", "Down", "Left", "L2", "R2", "L1", "R1", "Triangle", "Circle",
    "Cross", "Square",
];
/// L3 and R3: a digital pad has neither, and always answers them as not pressed.
const ANALOG_ONLY: u16 = 0b110;
/// The pad's exchange after it has stopped answering, until it is deselected.
const DONE: u8 = 0xFF;

#[derive(Default, Clone, Copy, PartialEq)]
enum Ack {
    #[default]
    High,
    Due,
    Low,
}

#[derive(Default, Clone)]
pub struct Pad {
    ctrl: u32,
    mode: u32,
    baud: u32,
    rx: Option<u8>,
    sending: bool,
    done_at: u64,
    irq_flag: bool,
    /// Port 1's buttons, 1 = pressed (`BUTTONS`).
    pub buttons: u16,
    /// The buttons changed since the last cycle: noted on the pad lane.
    changed: bool,
    /// Where port 1's pad is in its exchange: the bytes it has answered, or DONE.
    step: u8,
    /// The byte arriving when sending is done, and whether the pad acknowledges it.
    answer: u8,
    acks: bool,
    /// /ACK: whether it is due or low, and the cycle it goes low or high again.
    ack: Ack,
    ack_at: u64,
}

pub fn names(buttons: u16) -> String {
    let held: Vec<&str> = (0..16).filter(|i| buttons & 1 << i != 0).map(|i| BUTTONS[i]).collect();
    if held.is_empty() {
        "none".into()
    } else {
        held.join(" ")
    }
}

impl Pad {
    fn selected(&self) -> bool {
        self.ctrl & 2 != 0 && self.ctrl & 1 << 13 == 0
    }

    pub fn set_buttons(&mut self, b: u16) {
        self.buttons = b & !ANALOG_ONLY;
        self.changed = true;
    }

    pub fn read(&mut self, off: u32) -> u32 {
        match off {
            0 => self.rx.take().unwrap_or(0xFF) as u32,
            4 => {
                1 | (self.rx.is_some() as u32) << 1
                    | ((!self.sending) as u32) << 2
                    | ((self.ack == Ack::Low) as u32) << 7
                    | (self.irq_flag as u32) << 9
            }
            8 => self.mode,
            0xA => self.ctrl,
            0xE => self.baud,
            _ => 0,
        }
    }

    /// The pad's answer to `b`, and whether it acknowledges it.
    fn exchange(&mut self, b: u8) -> (u8, bool) {
        if !self.selected() {
            return (0xFF, false);
        }
        let raw = !(self.buttons | ANALOG_ONLY) | ANALOG_ONLY;
        let (answer, acks, next) = match (self.step, b) {
            (0, 0x01) => (0xFF, true, 1),
            (1, 0x42) => (0x41, true, 2),
            (2, _) => (0x5A, true, 3),
            (3, _) => (raw as u8, true, 4),
            (4, _) => ((raw >> 8) as u8, false, DONE),
            _ => (0xFF, false, DONE),
        };
        self.step = next;
        (answer, acks)
    }

    pub fn write(&mut self, off: u32, v: u32, c: u64, trace: &mut Trace) {
        match off {
            0 => {
                let b = (v & 0xFF) as u8;
                let step = self.step;
                (self.answer, self.acks) = self.exchange(b);
                self.sending = true;
                self.done_at = c + (self.baud.max(1) as u64) * 8;
                let port = if self.ctrl & 1 << 13 != 0 { 2 } else { 1 };
                let a = self.answer;
                trace.point(Lane::Pad, c, "send", || {
                    if !self.selected() {
                        format!("SIO0 sent {b:02X}h with no port selected: FFh comes back")
                    } else if port == 2 {
                        format!("SIO0 sent {b:02X}h to port 2: nothing connected answers")
                    } else {
                        let what = match step {
                            0 if b == 0x01 => " (a controller is addressed)".into(),
                            1 if b == 0x42 => " (41h: a digital pad)".into(),
                            2 => " (5Ah: the buttons follow)".into(),
                            3 => format!(" (buttons 0-7: {}, 0 = pressed)", names(!a as u16 & 0xFF)),
                            4 => format!(" (buttons 8-15: {}, 0 = pressed)", names((!a as u16 & 0xFF) << 8)),
                            _ => " (the pad no longer answers until deselected)".into(),
                        };
                        format!("SIO0 sent {b:02X}h, the pad answers {a:02X}h{what}")
                    }
                });
            }
            8 => self.mode = v & 0xFFFF,
            0xA => {
                self.ctrl = v & 0xFFFF;
                if v & 0x10 != 0 {
                    self.irq_flag = false;
                }
                if v & 0x40 != 0 {
                    self.rx = None;
                    self.sending = false;
                    self.ack = Ack::High;
                }
                if !self.selected() {
                    self.step = 0;
                }
            }
            0xE => self.baud = v & 0xFFFF,
            _ => {}
        }
    }

    pub fn tick(&mut self, irq: &mut Irq, c: u64, trace: &mut Trace) {
        if self.changed {
            self.changed = false;
            let b = self.buttons;
            trace.point(Lane::Pad, c, "buttons", || format!("pad 1 buttons held: {}", names(b)));
        }
        if self.sending && c >= self.done_at {
            self.sending = false;
            self.rx = Some(self.answer);
            if self.acks {
                self.ack = Ack::Due;
                self.ack_at = c + PAD_ACK_DELAY;
            }
        }
        if self.ack == Ack::Due && c >= self.ack_at {
            self.ack = Ack::Low;
            self.ack_at = c + PAD_ACK_LEN;
            if self.ctrl & 1 << 12 != 0 {
                self.irq_flag = true;
                irq.raise(irq::PAD, c, trace);
            }
            trace.point(Lane::Pad, c, "ack", || "the pad pulls /ACK: it has more to send".into());
        }
        if self.ack == Ack::Low && c >= self.ack_at {
            self.ack = Ack::High;
        }
    }
}

impl Component for Pad {
    fn save(&self, w: &mut Writer) {
        for v in [self.ctrl, self.mode, self.baud] {
            w.u32(v);
        }
        w.opt_u32(self.rx.map(u32::from));
        w.bool(self.sending);
        w.u64(self.done_at);
        w.bool(self.irq_flag);
        w.u16(self.buttons);
        w.bool(self.changed);
        w.u8(self.step);
        w.u8(self.answer);
        w.bool(self.acks);
        w.u8(self.ack as u8);
        w.u64(self.ack_at);
    }
    fn restore(&mut self, r: &mut Reader) {
        self.ctrl = r.u32();
        self.mode = r.u32();
        self.baud = r.u32();
        self.rx = r.opt_u32().map(|v| v as u8);
        self.sending = r.bool();
        self.done_at = r.u64();
        self.irq_flag = r.bool();
        self.buttons = r.u16();
        self.changed = r.bool();
        self.step = r.u8();
        self.answer = r.u8();
        self.acks = r.bool();
        self.ack = [Ack::High, Ack::Due, Ack::Low][r.u8() as usize % 3];
        self.ack_at = r.u64();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    /// Sends `b` and runs until it has arrived and any /ACK is over: the answer, and whether /ACK
    /// was seen low.
    fn send(p: &mut Pad, irq: &mut Irq, c: &mut u64, b: u8, t: &mut Trace) -> (u8, bool) {
        p.write(0, b as u32, *c, t);
        let mut acked = false;
        for _ in 0..0x88 * 8 + PAD_ACK_DELAY + PAD_ACK_LEN + 10 {
            p.tick(irq, *c, t);
            acked |= p.read(4) & 1 << 7 != 0;
            *c += 1;
        }
        assert_ne!(p.read(4) & 2, 0, "a byte arrived");
        (p.read(0) as u8, acked)
    }

    fn pad() -> (Pad, Irq, u64) {
        let mut p = Pad::default();
        let mut t = Trace::default();
        p.write(0xE, 0x88, 0, &mut t);
        (p, Irq::default(), 0)
    }

    #[test]
    fn with_no_port_selected_ff_comes_back_and_nothing_acknowledges() {
        let (mut p, mut irq, mut c) = pad();
        let mut t = Trace::on();
        assert_eq!(send(&mut p, &mut irq, &mut c, 0x01, &mut t), (0xFF, false));
        assert_eq!(t.points[0].text, "SIO0 sent 01h with no port selected: FFh comes back");
    }

    #[test]
    fn the_digital_pad_answers_its_id_and_buttons() {
        let (mut p, mut irq, mut c) = pad();
        let mut t = Trace::on();
        p.set_buttons(1 << 3 | 1 << 14); // Start, Cross
        p.write(0xA, 0x1003, c, &mut t);
        let got: Vec<(u8, bool)> = [0x01, 0x42, 0, 0, 0].iter().map(|&b| send(&mut p, &mut irq, &mut c, b, &mut t)).collect();
        assert_eq!(got, [(0xFF, true), (0x41, true), (0x5A, true), (0xF7, true), (0xBF, false)]);
        assert_ne!(p.read(4) & 1 << 9, 0, "the /ACK interrupt is flagged");
        assert_ne!(irq.stat & 1 << irq::PAD, 0, "IRQ 7");
        assert!(t.points.iter().any(|p| p.text == "pad 1 buttons held: Start Cross"));
        assert!(t.points.iter().any(|p| p.text == "SIO0 sent 00h, the pad answers F7h (buttons 0-7: Start, 0 = pressed)"));
    }

    #[test]
    fn port_2_and_other_commands_get_no_answer() {
        let (mut p, mut irq, mut c) = pad();
        let mut t = Trace::default();
        p.write(0xA, 0x2003, c, &mut t); // port 2
        assert_eq!(send(&mut p, &mut irq, &mut c, 0x01, &mut t), (0xFF, false));
        p.write(0xA, 0x0003, c, &mut t); // port 1, a memory card's 81h
        assert_eq!(send(&mut p, &mut irq, &mut c, 0x81, &mut t), (0xFF, false));
        assert_eq!(send(&mut p, &mut irq, &mut c, 0x42, &mut t), (0xFF, false), "silent until deselected");
        p.write(0xA, 0, c, &mut t);
        p.write(0xA, 0x0003, c, &mut t);
        assert_eq!(send(&mut p, &mut irq, &mut c, 0x01, &mut t), (0xFF, true), "a new exchange");
        assert_eq!(irq.stat & 1 << irq::PAD, 0, "JOY_CTRL bit 12 is off: no IRQ 7");
    }
}
