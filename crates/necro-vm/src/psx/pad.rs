//! SIO0, the pad and memory card port (1F801040h-4Fh), with nothing connected: a byte written to
//! JOY_DATA is "sent" in 8 bit times (JOY_BAUD cycles each, ESTIMATE) and FFh comes back, and no
//! device pulls /ACK, so there is no interrupt 7. JOY_STAT: bit 0 ready to send, 1 a byte
//! received, 2 sending finished, 7 /ACK, 9 interrupt. JOY_CTRL bit 4 acknowledges, bit 6 resets.
//! SIO1 (1F801050h-5Fh) reads 0.

use crate::{Component, Lane, Reader, Trace, Writer};

#[derive(Default, Clone)]
pub struct Pad {
    ctrl: u32,
    mode: u32,
    baud: u32,
    rx: Option<u8>,
    sending: bool,
    done_at: u64,
    irq_flag: bool,
}

impl Pad {
    pub fn read(&mut self, off: u32) -> u32 {
        match off {
            0 => self.rx.take().unwrap_or(0xFF) as u32,
            4 => 1 | (self.rx.is_some() as u32) << 1 | ((!self.sending) as u32) << 2 | (self.irq_flag as u32) << 9,
            8 => self.mode,
            0xA => self.ctrl,
            0xE => self.baud,
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u32, c: u64, trace: &mut Trace) {
        match off {
            0 => {
                self.sending = true;
                self.done_at = c + (self.baud.max(1) as u64) * 8;
                let b = v & 0xFF;
                trace.point(Lane::Pad, c, "send", || format!("SIO0 sent {b:02X}h: nothing connected answers"));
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
                }
            }
            0xE => self.baud = v & 0xFFFF,
            _ => {}
        }
    }

    pub fn tick(&mut self, c: u64) {
        if self.sending && c >= self.done_at {
            self.sending = false;
            self.rx = Some(0xFF);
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
    }
    fn restore(&mut self, r: &mut Reader) {
        self.ctrl = r.u32();
        self.mode = r.u32();
        self.baud = r.u32();
        self.rx = r.opt_u32().map(|v| v as u8);
        self.sending = r.bool();
        self.done_at = r.u64();
        self.irq_flag = r.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn a_byte_sent_comes_back_as_ff_with_nothing_connected() {
        let mut p = Pad::default();
        let mut t = Trace::on();
        p.write(0xE, 0x88, 0, &mut t);
        p.write(0, 0x01, 10, &mut t);
        assert_eq!(p.read(4) & 2, 0, "nothing received yet");
        for c in 10..=10 + 0x88 * 8 {
            p.tick(c);
        }
        assert_ne!(p.read(4) & 2, 0);
        assert_eq!(p.read(0), 0xFF);
        assert_eq!(p.read(4) & (1 << 7), 0, "no /ACK");
        assert_eq!(t.points[0].text, "SIO0 sent 01h: nothing connected answers");
    }
}
