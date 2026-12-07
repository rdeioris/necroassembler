//! CD-ROM controller with no disc, enough for a BIOS to boot past it. Registers 1F801800h-03h,
//! banked by the index (1800h bits 0-1). A command (1801h, index 0) with its parameters (1802h)
//! is answered later by one or two interrupts (INT3 "acknowledged", then INT2 "done" or INT5
//! "error"), each with response bytes (read at 1801h). The next response waits until the
//! previous one is acknowledged (1803h, index 1). The status byte says "shell open": no disc.

use super::irq::{Irq, CDROM};
use super::timing::{CD_FIRST, CD_SECOND};
use crate::{Component, Lane, Reader, Trace, Writer};
use std::collections::VecDeque;

pub const STAT_NO_DISC: u8 = 0x10;

#[derive(Default, Clone)]
pub struct Cdrom {
    index: u8,
    params: Vec<u8>,
    response: VecDeque<u8>,
    ie: u8,
    flags: u8,
    /// (cycle it is due, INT number, bytes)
    queue: VecDeque<(u64, u8, Vec<u8>)>,
}

fn name(cmd: u8) -> &'static str {
    match cmd {
        0x01 => "GetStat",
        0x02 => "Setloc",
        0x06 => "ReadN",
        0x07 => "MotorOn",
        0x08 => "Stop",
        0x09 => "Pause",
        0x0A => "Init",
        0x0E => "Setmode",
        0x15 => "SeekL",
        0x16 => "SeekP",
        0x19 => "Test",
        0x1A => "GetID",
        0x1B => "ReadS",
        0x1E => "ReadTOC",
        _ => "(other)",
    }
}

impl Cdrom {
    pub fn read(&mut self, off: u32) -> u8 {
        match off {
            0 => {
                self.index
                    | (self.params.is_empty() as u8) << 3
                    | ((self.params.len() < 16) as u8) << 4
                    | (!self.response.is_empty() as u8) << 5
            }
            1 => self.response.pop_front().unwrap_or(0),
            3 => 0xE0 | if self.index & 1 == 0 { self.ie } else { self.flags },
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u8, c: u64, trace: &mut Trace) {
        match (off, self.index) {
            (0, _) => self.index = v & 3,
            (1, 0) => self.command(v, c, trace),
            (2, 0) => self.params.push(v),
            (2, 1) => self.ie = v & 0x1F,
            (3, 1) => {
                self.flags &= !(v & 0x1F);
                if v & 0x40 != 0 {
                    self.params.clear();
                }
            }
            _ => {}
        }
    }

    fn command(&mut self, cmd: u8, c: u64, trace: &mut Trace) {
        let p = std::mem::take(&mut self.params);
        trace.point(Lane::Cd, c, "command", || {
            if p.is_empty() {
                format!("CD-ROM command {}", name(cmd))
            } else {
                format!("CD-ROM command {} {:02X?}", name(cmd), p)
            }
        });
        let s = STAT_NO_DISC;
        let (first, second): (Vec<u8>, Option<(u8, Vec<u8>)>) = match cmd {
            0x19 if p.first() == Some(&0x20) => (vec![0x94, 0x09, 0x19, 0xC0], None),
            0x1A => (vec![s], Some((5, vec![0x08, 0x40, 0, 0, 0, 0, 0, 0]))),
            0x07..=0x0A => (vec![s], Some((2, vec![s]))),
            0x06 | 0x15 | 0x16 | 0x1B | 0x1E => {
                self.queue.push_back((c + CD_FIRST, 5, vec![s | 1, 0x80]));
                return;
            }
            _ => (vec![s], None),
        };
        self.queue.push_back((c + CD_FIRST, 3, first));
        if let Some((int, bytes)) = second {
            self.queue.push_back((c + CD_FIRST + CD_SECOND, int, bytes));
        }
    }

    /// Delivers the next due response once the previous one is acknowledged.
    pub fn tick(&mut self, irq: &mut Irq, c: u64, trace: &mut Trace) {
        if self.flags != 0 {
            return;
        }
        if matches!(self.queue.front(), Some((at, _, _)) if *at <= c) {
            let (_, int, bytes) = self.queue.pop_front().unwrap();
            trace.point(Lane::Cd, c, "response", || format!("CD-ROM INT{int} {:02X?}", bytes));
            self.response = bytes.into();
            self.flags = int;
            if self.flags & self.ie != 0 {
                irq.raise(CDROM, c, trace);
            }
        }
    }

    pub fn dma_read(&mut self) -> u32 {
        0
    }
}

impl Component for Cdrom {
    fn save(&self, w: &mut Writer) {
        w.u8(self.index);
        w.bytes(&self.params);
        w.bytes(&self.response.iter().copied().collect::<Vec<u8>>());
        w.u8(self.ie);
        w.u8(self.flags);
        w.u32(self.queue.len() as u32);
        for (at, int, bytes) in &self.queue {
            w.u64(*at);
            w.u8(*int);
            w.bytes(bytes);
        }
    }
    fn restore(&mut self, r: &mut Reader) {
        self.index = r.u8();
        self.params = r.bytes().to_vec();
        self.response = r.bytes().iter().copied().collect();
        self.ie = r.u8();
        self.flags = r.u8();
        let n = r.u32();
        self.queue = (0..n).map(|_| (r.u64(), r.u8(), r.bytes().to_vec())).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::irq::{Irq, CDROM};
    use crate::Trace;

    fn run(cd: &mut Cdrom, irq: &mut Irq, from: u64, n: u64) {
        let mut t = Trace::default();
        for c in from..from + n {
            cd.tick(irq, c, &mut t);
        }
    }

    #[test]
    fn get_id_answers_no_disc_in_two_steps() {
        let mut cd = Cdrom::default();
        let mut irq = Irq::default();
        let mut t = Trace::on();
        cd.write(0, 1, 0, &mut t);
        cd.write(2, 0x1F, 0, &mut t); // enable all responses
        cd.write(0, 0, 0, &mut t);
        cd.write(1, 0x1A, 0, &mut t); // GetID
        assert_eq!(t.points[0].text, "CD-ROM command GetID");
        run(&mut cd, &mut irq, 1, 30_000);
        assert_ne!(irq.stat & (1 << CDROM), 0);
        cd.write(0, 1, 0, &mut t);
        assert_eq!(cd.read(3) & 7, 3, "INT3 first");
        assert_eq!(cd.read(1), STAT_NO_DISC);
        cd.write(3, 0x1F, 0, &mut t); // acknowledge
        irq.write(0, 0);
        run(&mut cd, &mut irq, 30_001, 60_000);
        assert_eq!(cd.read(3) & 7, 5, "then INT5: no disc");
        assert_eq!((cd.read(1), cd.read(1)), (0x08, 0x40));
    }

    #[test]
    fn status_register_reports_the_parameter_fifo() {
        let mut cd = Cdrom::default();
        assert_eq!(cd.read(0) & 0x18, 0x18, "parameter FIFO empty and not full");
        let mut t = Trace::default();
        cd.write(2, 0x20, 0, &mut t);
        assert_eq!(cd.read(0) & 0x08, 0, "a parameter waits");
    }
}
