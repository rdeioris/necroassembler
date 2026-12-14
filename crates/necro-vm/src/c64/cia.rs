//! The MOS 6526 CIA, after its datasheet, with the pipeline delays of the published "CIA timing"
//! notes (as a description; `timing::CIA_*`). The C64 has two: CIA 1 at $DC00 (the keyboard and
//! the joysticks, its /IRQ on the CPU's IRQ) and CIA 2 at $DD00 (the VIC-II's bank, the serial
//! bus, the user port, its /IRQ on the CPU's NMI). Each decodes 4 address lines (mirrored every 16
//! bytes):
//!
//! | Reg | Read                                    | Write                                    |
//! |-----|-----------------------------------------|------------------------------------------|
//! | 0-1 | PRA, PRB: the pins' levels              | the output registers                     |
//! | 2-3 | DDRA, DDRB (1 = output)                 | the same                                 |
//! | 4-5 | timer A's counter, low and high         | its latch; the high byte loads a stopped  |
//! |     |                                         | timer                                    |
//! | 6-7 | timer B's, the same                     | the same                                 |
//! | 8-B | TOD: 10ths, seconds, minutes, hours     | the clock, or the alarm with CRB bit 7   |
//! | C   | SDR, the serial data register           | the same (output mode: sends it)         |
//! | D   | ICR: the flags and IR; clears them      | the mask: bit 7 sets, else clears, bits  |
//! | E-F | CRA, CRB (bit 4 reads 0)                | the control registers                    |
//!
//! **The timers.** A 16-bit counter and latch each. Started (CRx bit 0), a timer counts down once
//! a cycle (timer A when CRA bit 5 is 0; bit 5 counts CNT's edges, and nothing drives CNT here);
//! timer B by CRB bits 5-6: φ2, CNT, timer A's underflows, or A's underflows while CNT is high
//! (CNT is pulled up, so the same). When a counting timer is at 0 it underflows instead of counting:
//! the latch is reloaded, its ICR flag is set, and in one-shot mode (bit 3) START clears. A timer
//! with latch N underflows every N + 1 counts. The LOAD strobe (bit 4) moves the latch into the
//! counter, and so does a write of the high byte while the timer is stopped. START and LOAD act one
//! cycle late (`CIA_START_DELAY`, `CIA_LOAD_DELAY`): the cycle a load happens, the timer doesn't
//! count. PB6 and PB7 carry the timers' outputs when CRx bit 1 is set: a one-cycle pulse after
//! each underflow, or (bit 2) a level that toggles on each underflow and goes high on START.
//!
//! **TOD** counts in BCD: tenths, seconds, minutes, hours 1-12 with PM in bit 7 (11:59:59.9 AM
//! goes to 12:00:00.0 PM, 12 goes to 1). It steps once every 5 pulses of the 50 Hz input with CRA
//! bit 7 set, every 6 without (the input is the mains: `timing::TOD_HZ`). Writing the hours stops
//! it, writing the tenths starts it; reading the hours latches all four registers until the tenths
//! are read. With CRB bit 7 set the writes go to the alarm; when the time equals the alarm (after a
//! step or a write), ICR bit 2 is set. Not modelled: the 6526's AM/PM flip on writing hour 12.
//! ESTIMATE: at power-on the clock runs from 1:00:00.0 AM (the datasheet doesn't say).
//!
//! **The interrupts.** ICR's flags: timer A (bit 0), timer B (1), the alarm (2), the serial port
//! (3), FLAG (4, never pulsed here). A read gives them with bit 7 (IR) set while /IRQ is low (the
//! datasheet ties the two), then clears them all and releases /IRQ. /IRQ goes low `CIA_IRQ_DELAY` cycles after an
//! enabled flag is set (or the mask enables one already set) and stays low until the read.
//!
//! **The serial port** only sends: in output mode (CRA bit 6), writing SDR sets the SP flag after
//! `CIA_SDR_UNDERFLOWS` timer A underflows (ESTIMATE). Input mode never receives (CNT is idle).
//!
//! **A cycle**: the CPU's access (`read`, `write`) in its phase 2, then `tick` at the cycle's end.
//! So a value written on cycle T is first counted at the end of cycle T + 1, and a read on cycle T
//! sees the counter as the tick of cycle T - 1 left it.

use super::timing::{CIA_IRQ_DELAY, CIA_LOAD_DELAY, CIA_SDR_UNDERFLOWS, CIA_START_DELAY};
use crate::{Component, Reader, Writer};

/// The control registers' bits (CRA and CRB): start the timer.
pub const CR_START: u8 = 0x01;
/// The timer's output on PB6 (A) or PB7 (B).
pub const CR_PBON: u8 = 0x02;
/// That output toggles on each underflow (else a one-cycle pulse).
pub const CR_TOGGLE: u8 = 0x04;
/// Stop after one underflow.
pub const CR_ONESHOT: u8 = 0x08;
/// Strobe: move the latch into the counter.
pub const CR_LOAD: u8 = 0x10;
/// CRA: the serial port sends.
pub const CRA_SPMODE: u8 = 0x40;
/// CRA: the TOD input is 50 Hz.
pub const CRA_TODIN: u8 = 0x80;
/// CRB: TOD writes set the alarm.
pub const CRB_ALARM: u8 = 0x80;

/// The ICR's flags: timer A underflowed.
pub const ICR_TA: u8 = 0x01;
/// Timer B underflowed.
pub const ICR_TB: u8 = 0x02;
/// The TOD reached the alarm.
pub const ICR_ALARM: u8 = 0x04;
/// The serial port sent its byte.
pub const ICR_SP: u8 = 0x08;
/// The FLAG pin fell.
pub const ICR_FLAG: u8 = 0x10;

/// What the TOD registers keep: 10ths (4 bits), seconds and minutes (7), hours (PM and 5).
const TOD_MASK: [u8; 4] = [0x0F, 0x7F, 0x7F, 0x9F];

/// A pipeline's output: the bit pushed `delay` ticks ago.
fn due(history: u8, delay: u32) -> bool {
    history >> (delay - 1) & 1 != 0
}

/// One of the two interval timers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timer {
    pub latch: u16,
    pub counter: u16,
    /// The control register as written, LOAD apart (it is a strobe).
    pub cr: u8,
    /// START as each of the last ticks left it, newest in bit 0.
    run: u8,
    /// The load requests of the last ticks, newest in bit 0, and one made this cycle.
    load: u8,
    load_req: bool,
    /// The toggle output's level.
    pub toggle: bool,
    /// The last tick underflowed (the pulse output's level).
    pub underflow: bool,
}

impl Timer {
    /// At reset: the latch all ones, stopped.
    fn new() -> Timer {
        let (run, load) = (0, 0);
        Timer { latch: 0xFFFF, counter: 0xFFFF, cr: 0, run, load, load_req: false, toggle: false, underflow: false }
    }

    fn write_cr(&mut self, v: u8) {
        if v & CR_START != 0 && self.cr & CR_START == 0 {
            self.toggle = true;
        }
        self.cr = v & !CR_LOAD;
        if v & CR_LOAD != 0 {
            self.load_req = true;
        }
    }

    fn write_lo(&mut self, v: u8) {
        self.latch = (self.latch & 0xFF00) | v as u16;
    }

    fn write_hi(&mut self, v: u8) {
        self.latch = (self.latch & 0x00FF) | (v as u16) << 8;
        if self.cr & CR_START == 0 {
            self.load_req = true;
        }
    }

    /// The timer is counting (START, as the pipeline sees it).
    pub fn running(&self) -> bool {
        due(self.run, CIA_START_DELAY)
    }

    /// The end of a cycle; `input` is this cycle's count (φ2, or timer A's underflow for B).
    /// True if the timer underflowed.
    fn tick(&mut self, input: bool) -> bool {
        self.underflow = false;
        if due(self.load, CIA_LOAD_DELAY) {
            self.counter = self.latch;
        } else if self.running() && input {
            if self.counter == 0 {
                self.underflow = true;
                self.counter = self.latch;
                self.toggle = !self.toggle;
                if self.cr & CR_ONESHOT != 0 {
                    self.cr &= !CR_START;
                    self.run = 0;
                }
            } else {
                self.counter -= 1;
            }
        }
        self.run = self.run << 1 | (self.cr & CR_START != 0) as u8;
        self.load = self.load << 1 | self.load_req as u8;
        self.load_req = false;
        self.underflow
    }

    /// The output on PB6 (A) or PB7 (B).
    fn pb(&self) -> bool {
        if self.cr & CR_TOGGLE != 0 {
            self.toggle
        } else {
            self.underflow
        }
    }
}

impl Component for Timer {
    fn save(&self, w: &mut Writer) {
        w.u16(self.latch);
        w.u16(self.counter);
        w.u8(self.cr);
        w.u8(self.run);
        w.u8(self.load);
        w.bool(self.load_req);
        w.bool(self.toggle);
        w.bool(self.underflow);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.latch = r.u16();
        self.counter = r.u16();
        self.cr = r.u8();
        self.run = r.u8();
        self.load = r.u8();
        self.load_req = r.bool();
        self.toggle = r.bool();
        self.underflow = r.bool();
    }
}

/// A 6526.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cia {
    pub pra: u8,
    pub prb: u8,
    pub ddra: u8,
    pub ddrb: u8,
    pub ta: Timer,
    pub tb: Timer,
    /// The clock: 10ths, seconds, minutes, hours.
    pub tod: [u8; 4],
    pub alarm: [u8; 4],
    /// The registers latched by a read of the hours, until the 10ths are read.
    pub tod_latch: Option<[u8; 4]>,
    pub tod_running: bool,
    /// Input pulses since the last step.
    pub tod_divider: u8,
    pub sdr: u8,
    /// Timer A underflows before the byte being sent is out (0: none being sent).
    pub sdr_shift: u8,
    /// The ICR's flags and the mask.
    pub icr: u8,
    pub mask: u8,
    /// /IRQ is low.
    pub irq: bool,
    /// The enabled-flag condition of the last ticks, newest in bit 0.
    irq_history: u8,
}

impl Default for Cia {
    fn default() -> Self {
        Cia::new()
    }
}

impl Cia {
    /// After RESET: everything 0 but the timer latches, all ones.
    pub fn new() -> Cia {
        Cia {
            pra: 0,
            prb: 0,
            ddra: 0,
            ddrb: 0,
            ta: Timer::new(),
            tb: Timer::new(),
            tod: [0, 0, 0, 0x01],
            alarm: [0; 4],
            tod_latch: None,
            tod_running: true,
            tod_divider: 0,
            sdr: 0,
            sdr_shift: 0,
            icr: 0,
            mask: 0,
            irq: false,
            irq_history: 0,
        }
    }

    /// Port A as the CIA drives it: outputs at their register's level, inputs pulled high.
    pub fn pa_out(&self) -> u8 {
        self.pra | !self.ddra
    }

    /// Port B as the CIA drives it, PB6 and PB7 carrying the timers' outputs when CRx bit 1 says.
    pub fn pb_out(&self) -> u8 {
        let mut v = self.prb | !self.ddrb;
        if self.ta.cr & CR_PBON != 0 {
            v = (v & !0x40) | (self.ta.pb() as u8) << 6;
        }
        if self.tb.cr & CR_PBON != 0 {
            v = (v & !0x80) | (self.tb.pb() as u8) << 7;
        }
        v
    }

    /// The ICR as a read gives it: IR (bit 7) is the /IRQ output's state, as the datasheet ties
    /// them, so a read on the cycle between an enabled flag and /IRQ going low gives the flag alone.
    fn icr_value(&self) -> u8 {
        self.icr | (self.irq as u8) << 7
    }

    /// Register `reg` (0-15) without side effects; `pins` is the port's level for PRA and PRB (the
    /// machine works it out from `pa_out`/`pb_out` and what is plugged in).
    pub fn peek(&self, reg: u8, pins: u8) -> u8 {
        let tod = self.tod_latch.unwrap_or(self.tod);
        match reg & 0x0F {
            0 | 1 => pins,
            2 => self.ddra,
            3 => self.ddrb,
            4 => self.ta.counter as u8,
            5 => (self.ta.counter >> 8) as u8,
            6 => self.tb.counter as u8,
            7 => (self.tb.counter >> 8) as u8,
            8 => tod[0],
            9 => tod[1],
            10 => tod[2],
            11 => tod[3],
            12 => self.sdr,
            13 => self.icr_value(),
            14 => self.ta.cr,
            _ => self.tb.cr,
        }
    }

    /// A read: the hours latch TOD, the 10ths release it, ICR clears.
    pub fn read(&mut self, reg: u8, pins: u8) -> u8 {
        let v = self.peek(reg, pins);
        match reg & 0x0F {
            8 => self.tod_latch = None,
            11 => {
                let latch = *self.tod_latch.get_or_insert(self.tod);
                return latch[3];
            }
            13 => {
                self.icr = 0;
                self.irq = false;
                self.irq_history = 0;
            }
            _ => {}
        }
        v
    }

    /// A write of register `reg` (0-15).
    pub fn write(&mut self, reg: u8, v: u8) {
        match reg & 0x0F {
            0 => self.pra = v,
            1 => self.prb = v,
            2 => self.ddra = v,
            3 => self.ddrb = v,
            4 => self.ta.write_lo(v),
            5 => self.ta.write_hi(v),
            6 => self.tb.write_lo(v),
            7 => self.tb.write_hi(v),
            r @ 8..=11 => {
                let i = (r - 8) as usize;
                if self.tb.cr & CRB_ALARM != 0 {
                    self.alarm[i] = v & TOD_MASK[i];
                } else {
                    self.tod[i] = v & TOD_MASK[i];
                    match i {
                        3 => self.tod_running = false,
                        0 => {
                            self.tod_running = true;
                            self.tod_divider = 0;
                        }
                        _ => {}
                    }
                }
                self.check_alarm();
            }
            12 => {
                self.sdr = v;
                if self.ta.cr & CRA_SPMODE != 0 {
                    self.sdr_shift = CIA_SDR_UNDERFLOWS;
                }
            }
            13 => {
                if v & 0x80 != 0 {
                    self.mask |= v & 0x1F;
                } else {
                    self.mask &= !(v & 0x1F);
                }
            }
            14 => {
                self.ta.write_cr(v);
                if v & CRA_SPMODE == 0 {
                    self.sdr_shift = 0;
                }
            }
            _ => self.tb.write_cr(v),
        }
    }

    fn check_alarm(&mut self) {
        if self.tod == self.alarm {
            self.icr |= ICR_ALARM;
        }
    }

    /// TOD's step: a tenth of a second.
    fn tod_step(&mut self) {
        fn bcd_inc(v: u8) -> u8 {
            if v & 0x0F >= 9 {
                (v & 0xF0).wrapping_add(0x10)
            } else {
                v + 1
            }
        }
        let t = &mut self.tod;
        if t[0] < 9 {
            t[0] += 1;
            return;
        }
        t[0] = 0;
        t[1] = bcd_inc(t[1]) & 0x7F;
        if t[1] < 0x60 {
            return;
        }
        t[1] = 0;
        t[2] = bcd_inc(t[2]) & 0x7F;
        if t[2] < 0x60 {
            return;
        }
        t[2] = 0;
        let (pm, h) = (t[3] & 0x80, t[3] & 0x1F);
        t[3] = match h {
            0x11 => 0x12 | (pm ^ 0x80),
            0x12 => 0x01 | pm,
            _ => bcd_inc(h) & 0x1F | pm,
        };
    }

    /// The end of a cycle; `tod_pulse` is the 50 Hz input's edge.
    pub fn tick(&mut self, tod_pulse: bool) {
        let ua = self.ta.tick(self.ta.cr & 0x20 == 0);
        let b_input = match (self.tb.cr >> 5) & 3 {
            0 => true,
            1 => false,
            _ => ua,
        };
        if self.tb.tick(b_input) {
            self.icr |= ICR_TB;
        }
        if ua {
            self.icr |= ICR_TA;
            if self.sdr_shift > 0 {
                self.sdr_shift -= 1;
                if self.sdr_shift == 0 {
                    self.icr |= ICR_SP;
                }
            }
        }
        if tod_pulse && self.tod_running {
            self.tod_divider += 1;
            let n = if self.ta.cr & CRA_TODIN != 0 { 5 } else { 6 };
            if self.tod_divider >= n {
                self.tod_divider = 0;
                self.tod_step();
                self.check_alarm();
            }
        }
        if due(self.irq_history, CIA_IRQ_DELAY) {
            self.irq = true;
        }
        self.irq_history = self.irq_history << 1 | (self.icr & self.mask != 0) as u8;
    }
}

impl Component for Cia {
    fn save(&self, w: &mut Writer) {
        for v in [self.pra, self.prb, self.ddra, self.ddrb] {
            w.u8(v);
        }
        self.ta.save(w);
        self.tb.save(w);
        for v in self.tod.iter().chain(&self.alarm) {
            w.u8(*v);
        }
        w.bool(self.tod_latch.is_some());
        for v in self.tod_latch.unwrap_or_default() {
            w.u8(v);
        }
        w.bool(self.tod_running);
        w.u8(self.tod_divider);
        w.u8(self.sdr);
        w.u8(self.sdr_shift);
        w.u8(self.icr);
        w.u8(self.mask);
        w.bool(self.irq);
        w.u8(self.irq_history);
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in [&mut self.pra, &mut self.prb, &mut self.ddra, &mut self.ddrb] {
            *v = r.u8();
        }
        self.ta.restore(r);
        self.tb.restore(r);
        for v in self.tod.iter_mut().chain(self.alarm.iter_mut()) {
            *v = r.u8();
        }
        let latched = r.bool();
        let latch = [r.u8(), r.u8(), r.u8(), r.u8()];
        self.tod_latch = latched.then_some(latch);
        self.tod_running = r.bool();
        self.tod_divider = r.u8();
        self.sdr = r.u8();
        self.sdr_shift = r.u8();
        self.icr = r.u8();
        self.mask = r.u8();
        self.irq = r.bool();
        self.irq_history = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cycles 0..n: `at(cycle, cia)` makes the CPU's access, then the cycle's tick. Returns the
    /// cycles whose tick timer A (or B) underflowed.
    fn run(c: &mut Cia, n: u32, mut at: impl FnMut(u32, &mut Cia)) -> (Vec<u32>, Vec<u32>) {
        let (mut a, mut b) = (vec![], vec![]);
        for t in 0..n {
            at(t, c);
            c.tick(false);
            if c.ta.underflow {
                a.push(t);
            }
            if c.tb.underflow {
                b.push(t);
            }
            // the flags follow the underflows
            let flags = (c.ta.underflow as u8) | (c.tb.underflow as u8) << 1;
            assert_eq!(c.icr & flags, flags);
        }
        (a, b)
    }

    fn timer_a(latch: u16) -> Cia {
        let mut c = Cia::new();
        c.write(4, latch as u8);
        c.write(5, (latch >> 8) as u8);
        c
    }

    #[test]
    fn a_continuous_timer_underflows_every_latch_plus_one_cycles() {
        let mut c = timer_a(5);
        // the high byte loaded the stopped timer at the end of the cycle after the write
        assert_eq!(c.ta.counter, 0xFFFF);
        c.tick(false);
        c.tick(false);
        assert_eq!(c.ta.counter, 5);
        let mut reads = vec![];
        let (a, _) = run(&mut c, 20, |t, c| {
            if t == 0 {
                c.write(14, CR_START);
            }
            reads.push(c.read(4, 0));
        });
        // written on cycle 0, counted first at the end of cycle 1, so read 4 on cycle 2
        assert_eq!(&reads[..9], &[5, 5, 4, 3, 2, 1, 0, 5, 4]);
        assert_eq!(a, [6, 12, 18]);
        assert_eq!(c.read(14, 0), CR_START);
    }

    #[test]
    fn force_load_and_start_together() {
        let mut c = Cia::new();
        c.write(4, 3);
        c.write(14, CR_START | CR_ONESHOT); // started: the latch's high byte goes in without a load
        c.write(5, 0);
        assert!(!c.ta.load_req);
        let mut c = Cia::new();
        c.write(4, 3);
        c.write(5, 0);
        c.tick(false);
        c.tick(false);
        c.ta.counter = 0x1234;
        let mut reads = vec![];
        let (a, _) = run(&mut c, 12, |t, c| {
            if t == 0 {
                c.write(14, CR_START | CR_LOAD);
            }
            reads.push(c.read(4, 0));
        });
        // the load at the end of cycle 1 (no count that cycle), counting from cycle 2
        assert_eq!(&reads[..8], &[0x34, 0x34, 3, 2, 1, 0, 3, 2]);
        assert_eq!(a, [5, 9]);
        assert_eq!(c.read(14, 0), CR_START, "LOAD is a strobe");
    }

    #[test]
    fn a_force_load_while_counting_skips_that_cycles_count() {
        let mut c = timer_a(100);
        c.tick(false);
        c.tick(false);
        let mut reads = vec![];
        run(&mut c, 12, |t, c| {
            match t {
                0 => c.write(14, CR_START),
                5 => c.write(14, CR_START | CR_LOAD),
                _ => {}
            }
            reads.push(c.read(4, 0));
        });
        assert_eq!(reads, [100, 100, 99, 98, 97, 96, 95, 100, 99, 98, 97, 96]);
    }

    #[test]
    fn a_one_shot_timer_underflows_once_and_stops() {
        let mut c = timer_a(4);
        c.tick(false);
        c.tick(false);
        let (a, _) = run(&mut c, 30, |t, c| {
            if t == 0 {
                c.write(14, CR_START | CR_ONESHOT);
            }
        });
        assert_eq!(a, [5]);
        assert_eq!((c.ta.counter, c.read(14, 0)), (4, CR_ONESHOT), "reloaded, START cleared");
    }

    #[test]
    fn timer_b_counts_timer_a_underflows() {
        let mut c = timer_a(2);
        c.write(6, 1);
        c.write(7, 0);
        let (a, b) = run(&mut c, 40, |t, c| {
            if t == 0 {
                c.write(14, CR_START | CR_LOAD);
                c.write(15, CR_START | CR_LOAD | 0x40);
            }
        });
        assert_eq!(&a[..6], &[4, 7, 10, 13, 16, 19]);
        // B: 1, then 0 on A's first underflow, underflows on the second: every 2 of A's
        assert_eq!(&b[..3], &[7, 13, 19]);
        // CRB bits 5-6 = 01 counts CNT, which never moves
        let mut c = timer_a(2);
        let (_, b) = run(&mut c, 40, |t, c| {
            if t == 0 {
                c.write(14, CR_START | CR_LOAD);
                c.write(15, CR_START | CR_LOAD | 0x20);
            }
        });
        assert!(b.is_empty());
    }

    #[test]
    fn the_icr_flags_irq_a_cycle_late_and_a_read_clears_it() {
        let mut c = timer_a(3);
        c.write(13, 0x81);
        assert_eq!(c.mask, ICR_TA);
        let mut irq = vec![];
        let mut icr = vec![];
        run(&mut c, 9, |t, c| {
            if t == 0 {
                c.write(14, CR_START | CR_LOAD);
            }
            irq.push(c.irq);
            icr.push(c.peek(13, 0));
        });
        // underflow at the end of cycle 5: the flag reads on 6, /IRQ low (and IR with it) after
        // cycle 6's tick
        assert_eq!(&icr[5..], &[0, 0x01, 0x81, 0x81]);
        assert_eq!(&irq[5..], &[false, false, true, true]);
        assert_eq!(c.read(13, 0), 0x81);
        assert!(!c.irq);
        assert_eq!(c.read(13, 0), 0);
        // a flag set while masked reads without IR and doesn't pull /IRQ...
        let mut c = timer_a(0);
        c.write(14, CR_START | CR_LOAD);
        for _ in 0..4 {
            c.tick(false);
        }
        assert_eq!((c.peek(13, 0), c.irq), (0x01, false));
        // ...until the mask enables it, a cycle late
        c.write(13, 0x81);
        c.tick(false);
        assert!(!c.irq);
        c.tick(false);
        assert!(c.irq);
        // clearing the mask bits doesn't release /IRQ: only the read does
        c.write(13, 0x01);
        assert_eq!(c.mask, 0);
        c.tick(false);
        assert!(c.irq);
    }

    #[test]
    fn a_read_on_the_cycle_of_an_underflow_leaves_its_flag() {
        let mut c = timer_a(3);
        c.write(13, 0x81);
        let mut got = vec![];
        run(&mut c, 12, |t, c| {
            if t == 0 {
                c.write(14, CR_START | CR_LOAD);
            }
            if t == 5 {
                got.push(c.read(13, 0)); // the underflow happens at this cycle's end
            }
        });
        assert_eq!(got, [0]);
        assert!(c.irq);
    }

    #[test]
    fn tod_counts_bcd_with_am_pm_latches_and_alarms() {
        let mut c = Cia::new();
        c.write(14, CRA_TODIN);
        assert!(c.tod_running);
        c.write(11, 0x91); // 11 PM: stops the clock
        assert!(!c.tod_running);
        c.write(10, 0x59);
        c.write(9, 0x59);
        c.write(8, 0x09); // starts it
        let pulse = |c: &mut Cia, n: u32| {
            for _ in 0..n {
                c.tick(true);
            }
        };
        pulse(&mut c, 4);
        assert_eq!(c.tod, [9, 0x59, 0x59, 0x91]);
        pulse(&mut c, 1);
        assert_eq!(c.tod, [0, 0, 0, 0x12], "midnight: 12 AM");
        // the hours latch the four registers until the 10ths are read
        assert_eq!(c.read(11, 0), 0x12);
        pulse(&mut c, 10);
        assert_eq!((c.read(10, 0), c.read(9, 0), c.read(8, 0)), (0, 0, 0));
        assert_eq!(c.read(8, 0), 2, "released");
        // the alarm, at 12:00:00.4 AM
        c.write(15, CRB_ALARM);
        c.write(11, 0x12);
        c.write(10, 0);
        c.write(9, 0);
        c.write(8, 4);
        assert!(c.tod_running, "alarm writes don't stop the clock");
        pulse(&mut c, 9);
        assert_eq!(c.icr & ICR_ALARM, 0);
        pulse(&mut c, 1);
        assert_eq!(c.icr & ICR_ALARM, ICR_ALARM);
        // 60 Hz input: 6 pulses a tenth; 12:59:59.9 PM goes to 1 PM
        let mut c = Cia::new();
        c.write(11, 0x92);
        c.write(10, 0x59);
        c.write(9, 0x59);
        c.write(8, 9);
        pulse(&mut c, 5);
        assert_eq!(c.tod[0], 9);
        pulse(&mut c, 1);
        assert_eq!(c.tod, [0, 0, 0, 0x81]);
        // 11:59:59.9 AM goes to 12 PM
        c.write(11, 0x11);
        c.write(10, 0x59);
        c.write(9, 0x59);
        c.write(8, 9);
        pulse(&mut c, 6);
        assert_eq!(c.tod[3], 0x92);
    }

    #[test]
    fn the_timer_outputs_reach_port_b() {
        let mut c = timer_a(1);
        c.write(3, 0x00);
        c.write(14, CR_START | CR_LOAD | CR_PBON);
        let mut pb6 = vec![];
        for _ in 0..8 {
            c.tick(false);
            pb6.push(c.pb_out() >> 6 & 1);
        }
        // underflows at the ends of cycles 3, 5, 7: a pulse a cycle long
        assert_eq!(pb6, [0, 0, 0, 1, 0, 1, 0, 1]);
        let mut c = timer_a(1);
        c.write(14, CR_START | CR_LOAD | CR_PBON | CR_TOGGLE);
        let mut pb6 = vec![];
        for _ in 0..8 {
            c.tick(false);
            pb6.push(c.pb_out() >> 6 & 1);
        }
        assert_eq!(pb6, [1, 1, 1, 0, 0, 1, 1, 0], "high on START, toggled by each underflow");
    }

    #[test]
    fn the_serial_port_sends_a_byte_in_16_underflows() {
        let mut c = timer_a(0);
        c.write(14, CR_START | CR_LOAD | CRA_SPMODE);
        c.write(12, 0x55);
        let mut n = 0;
        while c.icr & ICR_SP == 0 {
            c.tick(false);
            n += c.ta.underflow as u32;
        }
        assert_eq!(n, 16);
    }

    #[test]
    fn save_and_restore_keep_everything() {
        let mut c = timer_a(7);
        c.write(14, CR_START | CR_LOAD);
        c.write(13, 0x81);
        c.read(11, 0);
        for _ in 0..13 {
            c.tick(true);
        }
        let mut w = Writer::new();
        c.save(&mut w);
        let mut d = Cia::new();
        let mut r = Reader::new(&w.buf);
        d.restore(&mut r);
        assert!(r.done());
        assert_eq!(c, d);
    }
}
