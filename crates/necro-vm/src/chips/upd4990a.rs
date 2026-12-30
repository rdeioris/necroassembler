//! NEC's uPD4990A, a serial calendar and clock, with its three parallel command inputs high (serial commands).
//! Written from its data sheet (IC-1755, 1997).
//!
//! DATA IN enters a 4-bit command register, whose last bit goes on into the 48-bit shift register while the
//! mode is Register Shift: 52 bits in a row, least significant first. STB takes the command register's command.
//! The 48 bits: seconds, minutes, hours and day (two BCD digits each, the units low), the day of the week (4
//! bits, 0 Sunday), the month (4 bits, 1-12) and the year (two BCD digits).
//!
//! The register commands (0-3) and the timing pulse's (4-15) are two groups: each keeps its last. A new command
//! acts at once (the sheet allows it 1 us, and Time Read 20). ESTIMATE: the interval pulse is low in the first
//! half of its interval, and a reset of its flag makes it low until the next half; the test mode is the sheet's
//! second one, 8192 Hz into the seconds.

use crate::{Component, Reader, Writer};

/// The crystal's frequency: how often `tick` is due.
pub const CRYSTAL_HZ: u32 = 32_768;

pub const COMMANDS: [&str; 16] = [
    "register hold",
    "register shift",
    "time set",
    "time read",
    "64 Hz pulse",
    "256 Hz pulse",
    "2048 Hz pulse",
    "4096 Hz pulse",
    "1 second interval",
    "10 second interval",
    "30 second interval",
    "60 second interval",
    "interval flag reset",
    "interval timer run",
    "interval timer stop",
    "test mode",
];
const HOLD: u8 = 0;
const SHIFT: u8 = 1;
const SET: u8 = 2;
const READ: u8 = 3;
const TEST: u8 = 15;
/// The intervals' lengths in 64ths of a second.
const INTERVALS: [u16; 4] = [64, 640, 1920, 3840];

/// The counters, in binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    pub year: u8,
    pub month: u8,
    pub day: u8,
    /// 0 is Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

fn bcd(v: u8) -> u64 {
    (v / 10 << 4 | v % 10) as u64
}

fn binary(v: u64) -> u8 {
    (v >> 4 & 15) as u8 * 10 + (v & 15) as u8
}

impl Time {
    pub fn to_bits(self) -> u64 {
        bcd(self.second)
            | bcd(self.minute) << 8
            | bcd(self.hour) << 16
            | bcd(self.day) << 24
            | (self.weekday as u64 & 15) << 32
            | (self.month as u64 & 15) << 36
            | bcd(self.year) << 40
    }

    pub fn from_bits(v: u64) -> Time {
        Time {
            second: binary(v),
            minute: binary(v >> 8),
            hour: binary(v >> 16),
            day: binary(v >> 24),
            weekday: (v >> 32 & 15) as u8,
            month: (v >> 36 & 15) as u8,
            year: binary(v >> 40),
        }
    }

    /// The days of the month: a year that 4 divides is a leap year.
    fn days(&self) -> u8 {
        match self.month {
            4 | 6 | 9 | 11 => 30,
            2 if self.year % 4 == 0 => 29,
            2 => 28,
            _ => 31,
        }
    }

    /// A second later.
    pub fn step(&mut self) {
        let next = |v: &mut u8, first: u8, last: u8| {
            let wraps = *v >= last;
            *v = if wraps { first } else { *v + 1 };
            wraps
        };
        let days = self.days();
        if next(&mut self.second, 0, 59) && next(&mut self.minute, 0, 59) && next(&mut self.hour, 0, 23) {
            next(&mut self.weekday, 0, 6);
            if next(&mut self.day, 1, days) && next(&mut self.month, 1, 12) {
                next(&mut self.year, 0, 99);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Upd4990a {
    pub time: Time,
    /// The crystal's cycles in this second: the 15-stage divider.
    divider: u16,
    pub command: u8,
    pub shift: u64,
    /// The register command and the pulse's that hold.
    pub mode: u8,
    pub pulse: u8,
    /// Time Set holds the counters until another register command.
    held: bool,
    test: bool,
    /// The interval timer: its 64ths of a second, whether it runs, its output.
    interval: u16,
    running: bool,
    flag: bool,
    clk: bool,
    stb: bool,
}

impl Upd4990a {
    pub fn new(time: Time) -> Upd4990a {
        Upd4990a {
            time,
            divider: 0,
            command: 0,
            shift: 0,
            mode: HOLD,
            pulse: 4,
            held: false,
            test: false,
            interval: 0,
            running: false,
            flag: false,
            clk: false,
            stb: false,
        }
    }

    /// The three input pins' levels; the command that STB took, if it rose.
    pub fn pins(&mut self, din: bool, clk: bool, stb: bool) -> Option<u8> {
        let (clocked, strobed) = (clk && !self.clk, stb && !self.stb);
        (self.clk, self.stb) = (clk, stb);
        if clocked {
            if self.mode == SHIFT {
                self.shift = self.shift >> 1 | (self.command as u64 & 1) << 47;
            }
            self.command = self.command >> 1 | (din as u8) << 3;
        }
        strobed.then(|| self.execute())
    }

    fn execute(&mut self) -> u8 {
        let c = self.command;
        // every command but the register's shift, set and read ends the test
        self.test = c == TEST || self.test && matches!(c, SHIFT | SET | READ);
        match c {
            HOLD..=READ => {
                self.mode = c;
                match c {
                    SET => {
                        self.time = Time::from_bits(self.shift);
                        self.held = true;
                        // stages 10 to 15
                        self.divider &= 0x1FF;
                    }
                    _ => {
                        self.held = false;
                        if c == READ {
                            self.shift = self.time.to_bits();
                        }
                    }
                }
            }
            4..=7 => {
                self.pulse = c;
                self.running = false;
            }
            8..=11 => {
                self.pulse = c;
                self.interval = 0;
                self.flag = false;
                self.running = true;
            }
            12 => self.flag = false,
            13 => {
                self.interval = 0;
                self.running = true;
            }
            14 => self.running = false,
            _ => {}
        }
        c
    }

    /// One cycle of the crystal.
    pub fn tick(&mut self) {
        self.divider += 1;
        if self.divider & 0x1FF == 0 && self.running && self.pulse >= 8 {
            let length = INTERVALS[self.pulse as usize - 8];
            self.interval = (self.interval + 1) % length;
            if self.interval == length / 2 {
                self.flag = true;
            } else if self.interval == 0 {
                self.flag = false;
            }
        }
        if self.test && self.divider & 3 == 0 {
            self.time.step();
        }
        if self.held {
            self.divider &= 0x1FF;
        }
        if self.divider == 0x8000 {
            self.divider = 0;
            if !self.test {
                self.time.step();
            }
        }
    }

    /// DATA OUT: the shift register's lowest bit, or a second's 1 Hz while it holds.
    pub fn data_out(&self) -> bool {
        match self.mode {
            HOLD | READ => self.divider >> 14 & 1 != 0,
            _ => self.shift & 1 != 0,
        }
    }

    /// TP, the timing pulse.
    pub fn tp(&self) -> bool {
        match self.pulse {
            4 => self.divider >> 8 & 1 != 0,
            5 => self.divider >> 6 & 1 != 0,
            6 => self.divider >> 3 & 1 != 0,
            7 => self.divider >> 2 & 1 != 0,
            _ => self.flag,
        }
    }
}

impl Component for Upd4990a {
    fn save(&self, w: &mut Writer) {
        let t = self.time;
        for v in [t.year, t.month, t.day, t.weekday, t.hour, t.minute, t.second, self.command, self.mode, self.pulse] {
            w.u8(v);
        }
        w.u64(self.shift);
        w.u16(self.divider);
        w.u16(self.interval);
        for v in [self.held, self.test, self.running, self.flag, self.clk, self.stb] {
            w.bool(v);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        let t = &mut self.time;
        for v in [
            &mut t.year,
            &mut t.month,
            &mut t.day,
            &mut t.weekday,
            &mut t.hour,
            &mut t.minute,
            &mut t.second,
            &mut self.command,
            &mut self.mode,
            &mut self.pulse,
        ] {
            *v = r.u8();
        }
        self.shift = r.u64();
        self.divider = r.u16();
        self.interval = r.u16();
        for v in [&mut self.held, &mut self.test, &mut self.running, &mut self.flag, &mut self.clk, &mut self.stb] {
            *v = r.bool();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Time = Time { year: 86, month: 11, day: 25, weekday: 6, hour: 2, minute: 23, second: 49 };

    fn send(c: &mut Upd4990a, bits: u64, count: u32) {
        for k in 0..count {
            let din = bits >> k & 1 != 0;
            c.pins(din, false, false);
            c.pins(din, true, false);
        }
        c.pins(false, false, false);
    }

    fn command(c: &mut Upd4990a, v: u8) {
        send(c, v as u64, 4);
        assert_eq!(c.pins(false, false, true), Some(v));
        assert_eq!(c.pins(false, false, false), None);
    }

    fn read(c: &mut Upd4990a) -> u64 {
        command(c, READ);
        command(c, SHIFT);
        let mut v = 0;
        for k in 0..48 {
            v |= (c.data_out() as u64) << k;
            send(c, 0, 1);
        }
        v
    }

    #[test]
    fn the_sheets_example_reads_bit_by_bit() {
        let mut c = Upd4990a::new(T);
        assert_eq!(read(&mut c), 0x86_B6_25_02_23_49);
        assert_eq!(Time::from_bits(0x86_B6_25_02_23_49), T);
    }

    #[test]
    fn a_time_set_holds_the_counters_until_the_next_register_command() {
        let mut c = Upd4990a::new(T);
        command(&mut c, SHIFT);
        // 48 bits, then the command: 52
        send(&mut c, 0x70_70_16_02_24_35 | (SET as u64) << 48, 52);
        assert_eq!(c.pins(false, false, true), Some(SET));
        c.pins(false, false, false);
        let july = Time { year: 70, month: 7, day: 16, weekday: 0, hour: 2, minute: 24, second: 35 };
        assert_eq!(c.time, july);
        (0..100_000).for_each(|_| c.tick());
        assert_eq!(c.time, july, "held");
        command(&mut c, 4);
        (0..40_000).for_each(|_| c.tick());
        assert_eq!(c.time, july, "a pulse command doesn't release them");
        command(&mut c, HOLD);
        // the divider's first 9 stages went on: up to a 64th less than the second
        (0..CRYSTAL_HZ - 512).for_each(|_| c.tick());
        assert_eq!(c.time, july);
        (0..512).for_each(|_| c.tick());
        assert_eq!(c.time.second, 36);
    }

    #[test]
    fn months_and_leap_years_end() {
        let at = |year, month, day| Time { year, month, day, weekday: 6, hour: 23, minute: 59, second: 59 };
        for (from, to) in [
            (at(90, 4, 30), (90, 5, 1)),
            (at(90, 1, 31), (90, 2, 1)),
            (at(91, 2, 28), (91, 3, 1)),
            (at(92, 2, 28), (92, 2, 29)),
            (at(92, 2, 29), (92, 3, 1)),
            (at(0, 2, 28), (0, 2, 29)),
            (at(99, 12, 31), (0, 1, 1)),
        ] {
            let mut t = from;
            t.step();
            assert_eq!((t.year, t.month, t.day), to, "{from:?}");
            assert_eq!((t.weekday, t.hour, t.minute, t.second), (0, 0, 0, 0));
        }
    }

    #[test]
    fn pulses_have_their_rates() {
        let edges = |cmd: u8, ticks: u32| {
            let mut c = Upd4990a::new(T);
            command(&mut c, cmd);
            let mut was = c.tp();
            (0..ticks)
                .filter(|_| {
                    c.tick();
                    let rose = c.tp() && !was;
                    was = c.tp();
                    rose
                })
                .count()
        };
        for (cmd, hz) in [(4, 64), (5, 256), (6, 2048), (7, 4096), (8, 1)] {
            assert_eq!(edges(cmd, CRYSTAL_HZ), hz, "command {cmd}");
        }
        assert_eq!(edges(9, 20 * CRYSTAL_HZ), 2);
        // 1 Hz on DATA OUT while the register holds
        let mut c = Upd4990a::new(T);
        let high = (0..CRYSTAL_HZ)
            .filter(|_| {
                c.tick();
                c.data_out()
            })
            .count();
        assert_eq!(high as u32, CRYSTAL_HZ / 2);
    }

    #[test]
    fn the_test_mode_races() {
        let mut c = Upd4990a::new(T);
        command(&mut c, TEST);
        (0..4 * 11).for_each(|_| c.tick());
        assert_eq!((c.time.minute, c.time.second), (24, 0));
        command(&mut c, HOLD);
        (0..400).for_each(|_| c.tick());
        assert_eq!(c.time.second, 0);
    }
}
