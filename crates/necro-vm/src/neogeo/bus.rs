//! The 68000's bus on the Neo Geo.
//!
//! | Addresses       | What answers                                                              |
//! |-----------------|---------------------------------------------------------------------------|
//! | $000000-$0FFFFF | the P ROM's first MB; its first 128 bytes, the vectors, from the system ROM until REG_SWPROM |
//! | $100000-$1FFFFF | 64 KB of work RAM, repeating                                              |
//! | $200000-$2FFFFF | a 1 MB bank of the P ROM; a word or an odd byte written chooses it        |
//! | $300000-$3DFFFF | registers                                                                 |
//! | $400000-$7FFFFF | the 8 KB palette bank the latch selects, repeating                        |
//! | $800000-$BFFFFF | the memory card                                                           |
//! | $C00000-$CFFFFF | the 128 KB system ROM, repeating                                          |
//! | $D00000-$DFFFFF | 64 KB of backup RAM, repeating (MVS)                                      |
//!
//! The registers answer to the address lines the wiki's decode masks name (Memory mapped registers), which
//! it calls unverified; the rest of each area is mirrors. An even byte and an odd byte are different
//! registers: a word access reaches both.
//!
//! Nothing else answers: the access completes with the open bus's value (the last word read) and
//! `happened.unmapped` says where, which the `unmapped` breakpoint, on from the start, turns into a stop.

use super::card::Card;
use super::cart::Cart;
use super::io::Io;
use super::latch::{self, Latch};
use super::lspc::{Events, Gfx, Lspc};
use super::options::{Board, Model, Options};
use super::timing::{master_hz, CARD_WAIT, IACK_VPA_WAIT, P1_WAIT, P2_WAIT, WATCHDOG_TICKS};
use super::ym2610::Ym2610;
use super::z80bus::SoundCpu;
use crate::chips::upd4990a::{self, Time, Upd4990a};
use crate::m68k::bus::{Access, CpuBus, Kind, Reply};
use crate::m68k::causes::{MEMORY_CARD, P2_ROM, P_ROM, VPA};
use crate::m68k::kind_name;
use crate::mem::{be16, set_be16};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub const RAM_SIZE: usize = 0x1_0000;
pub const BACKUP_SIZE: usize = 0x1_0000;
/// What the MVS's clock says at power-on, always the same so that a run can be repeated: noon of Thursday 26
/// April 1990, the day the console came out.
const START_TIME: Time = Time { year: 90, month: 4, day: 26, weekday: 4, hour: 12, minute: 0, second: 0 };

/// What the last cycle did that breakpoints look at. Cleared at the start of every tick.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Happened {
    /// A read's first and last byte address (instruction fetches and interrupt acknowledges not included).
    pub read: Option<(u32, u32)>,
    pub write: Option<(u32, u32)>,
    /// An access nothing answers, and what it was.
    pub unmapped: Option<String>,
    /// The latch's register written (its number in `latch::NAMES`).
    pub latch: Option<u8>,
    /// The P ROM's bank chosen.
    pub bank: Option<u8>,
    /// The watchdog ran out: the machine resets on the next tick.
    pub watchdog: bool,
    /// The 68000's command, and the Z80's reply.
    pub command: Option<u8>,
    pub reply: Option<u8>,
    /// The Z80's instruction that retired, the interrupts it took, a byte of data it read or wrote, and the
    /// window whose bank it chose (its place in `z80bus::WINDOWS`).
    pub z80_pc: Option<u16>,
    pub nmi: bool,
    pub z80_int: bool,
    pub z80_read: Option<u16>,
    pub z80_write: Option<u16>,
    pub z80_bank: Option<u8>,
}

pub struct System {
    pub opts: Options,
    pub cart: Cart,
    pub board: Board,
    /// Work RAM, and the MVS's backup RAM.
    pub ram: PagedMem,
    pub backup: PagedMem,
    pub card: Card,
    /// The MVS's clock chip, and the fraction of its crystal's cycle gone by, in units of `master_hz`.
    pub rtc: Upd4990a,
    rtc_phase: u32,
    pub latch: Latch,
    pub io: Io,
    pub lspc: Lspc,
    pub z80: SoundCpu,
    pub ym: Ym2610,
    /// The audio sample the last tick ended.
    pub sample: Option<(i16, i16)>,
    pub happened: Happened,
    /// The last word a read carried.
    pub open_bus: u16,
    /// Wait clocks given so far to the bus cycle in progress.
    waited: u8,
    /// Ticks since REG_DIPSW was last written.
    pub watchdog: u64,
}

impl System {
    pub fn new(cart: Cart, board: Board, opts: Options) -> System {
        System {
            opts,
            cart,
            board,
            ram: PagedMem::new(RAM_SIZE),
            backup: PagedMem::new(BACKUP_SIZE),
            card: Card::default(),
            rtc: Upd4990a::new(START_TIME),
            rtc_phase: 0,
            latch: Latch::default(),
            io: Io::default(),
            lspc: Lspc::default(),
            z80: SoundCpu::default(),
            ym: Ym2610::default(),
            sample: None,
            happened: Happened::default(),
            open_bus: 0,
            waited: 0,
            watchdog: 0,
        }
    }

    pub fn mvs(&self) -> bool {
        self.opts.model == Model::Mvs
    }

    /// The reset line, at power-on or from the watchdog: the latch goes to 0, the video chip's reset
    /// interrupt is pending. The memories stay.
    pub fn reset(&mut self) {
        self.latch = Latch::default();
        self.cart.bank = 0;
        self.lspc.irq = super::lspc::IRQ_RESET;
        self.z80.reset();
        self.ym.reset();
        self.waited = 0;
        self.watchdog = 0;
    }

    /// The fix tiles are the board's, which only the MVS has, not the cartridge's.
    pub fn board_fix(&self) -> bool {
        self.mvs() && !self.latch.on(latch::CART_ROMS)
    }

    /// One tick of what isn't a CPU, before the 68000's.
    pub fn tick(&mut self, trace: &mut Trace, cycle: u64) {
        self.happened = Happened::default();
        self.io.trace_inputs(trace, cycle);
        self.card.trace_inputs(trace, cycle);
        self.watchdog += 1;
        if self.watchdog == WATCHDOG_TICKS {
            self.happened.watchdog = true;
            trace.point(Lane::System, cycle, "watchdog", || "the watchdog ran out: reset".into());
        }
        if self.mvs() {
            // a tick is 2 mclk
            self.rtc_phase += 2 * upd4990a::CRYSTAL_HZ;
            if self.rtc_phase >= master_hz(Model::Mvs) {
                self.rtc_phase -= master_hz(Model::Mvs);
                self.rtc.tick();
            }
        }
        let gfx = Gfx {
            c: &self.cart.c,
            s: if self.board_fix() { &self.board.sfix } else { &self.cart.s },
            lo: &self.board.lo,
            shadow: self.latch.on(latch::SHADOW),
            palette1: self.latch.on(latch::PALETTE1),
        };
        self.lspc.events = Events::default();
        self.lspc.tick(&gfx, trace, cycle);
        self.sample = self.ym.tick(&self.cart.v1, &self.cart.v2, trace, cycle);
        self.z80_tick(trace, cycle);
    }

    fn palette_index(&self, addr: u32) -> usize {
        (self.latch.on(latch::PALETTE1) as usize) << 13 | addr as usize & 0x1FFE
    }

    fn rom_word(rom: &[u8], at: usize) -> u16 {
        u16::from_be_bytes([rom[at], rom.get(at + 1).copied().unwrap_or(0xFF)])
    }

    /// The word at an address that is only memory; None for a register or nothing.
    fn memory(&self, addr: u32) -> Option<u16> {
        let a = addr as usize & !1;
        match addr {
            0x00_0000..=0x00_007F if !self.latch.on(latch::CART_VECTORS) => Some(Self::rom_word(&self.board.system, a)),
            0x00_0000..=0x0F_FFFF | 0x20_0000..=0x2F_FFFF => {
                self.cart.offset(addr & !1).map(|o| Self::rom_word(&self.cart.p, o))
            }
            0x10_0000..=0x1F_FFFF => Some(be16(&self.ram, a & (RAM_SIZE - 1))),
            0x40_0000..=0x7F_FFFF => Some(be16(&self.lspc.palette, self.palette_index(addr))),
            0xC0_0000..=0xCF_FFFF => Some(Self::rom_word(&self.board.system, a & 0x1_FFFF)),
            0xD0_0000..=0xDF_FFFF if self.mvs() => Some(be16(&self.backup, a & (BACKUP_SIZE - 1))),
            _ => None,
        }
    }

    /// The word of registers at `addr`, or what each byte lane reads; None where nothing answers. No side
    /// effect: `read_word` adds those.
    fn registers(&self, addr: u32) -> Option<u16> {
        let (even, odd) = match addr & 0xFE_0000 {
            0x30_0000 => (
                self.io.pad(0),
                if addr & 0x80 == 0 { self.io.dips(&self.opts) } else { self.io.system_type(&self.opts) },
            ),
            0x32_0000 => (self.z80.reply, self.io.status_a(&self.opts) | self.clock_bits()),
            // UNVERIFIED: the other half of these reads as the open bus
            0x34_0000 => (self.io.pad(1), self.open_bus as u8),
            0x38_0000 => (self.io.status_b(&self.opts, self.card.status()), self.open_bus as u8),
            0x3A_0000 => return Some(self.open_bus),
            0x3C_0000 => return Some(self.lspc.peek(addr)),
            _ => return None,
        };
        Some(u16::from_be_bytes([even, odd]))
    }

    /// REG_STATUS_A's bits 7 and 6: the clock's DATA OUT and TP. The AES has none.
    fn clock_bits(&self) -> u8 {
        if self.mvs() {
            (self.rtc.data_out() as u8) << 7 | (self.rtc.tp() as u8) << 6
        } else {
            0xC0
        }
    }

    /// The byte the 68000 would read at `addr`, with no side effect; 0 where nothing answers.
    pub fn peek8(&self, addr: u32) -> u8 {
        let addr = addr & 0xFF_FFFF;
        let word = match addr {
            0x80_0000..=0xBF_FFFF => self.card.read(addr, self.latch.on(latch::CARD_NORMAL)),
            _ => self.memory(addr).or_else(|| self.registers(addr)).unwrap_or(0),
        };
        word.to_be_bytes()[addr as usize & 1]
    }

    fn unmapped(&mut self, kind: Kind, addr: u32, what: &str) {
        self.happened.unmapped = Some(format!("{} at {addr:06X}: {what}", kind_name(kind)));
    }

    fn read_word(&mut self, kind: Kind, addr: u32, byte: bool, trace: &mut Trace, cycle: u64) -> u16 {
        if let Some(v) = self.memory(addr) {
            return v;
        }
        let pad = |trace: &mut Trace, what: &str, v: u8| {
            trace.point(Lane::Pad, cycle, "read", || format!("read {what} = ${v:02X}"));
        };
        match addr & 0xFE_0000 {
            0x30_0000 if addr & 1 == 0 => pad(trace, "REG_P1CNT", self.io.pad(0)),
            0x34_0000 if addr & 1 == 0 => pad(trace, "REG_P2CNT", self.io.pad(1)),
            0x38_0000 if addr & 1 == 0 => pad(trace, "REG_STATUS_B", self.io.status_b(&self.opts, self.card.status())),
            0x3C_0000 => return self.lspc.read(addr, trace, cycle),
            _ => {}
        }
        if (0x80_0000..=0xBF_FFFF).contains(&addr) {
            // an odd byte doesn't reach the card
            if kind == Kind::Read && byte && addr & 1 == 1 {
                return 0xFFFF;
            }
            let v = self.card.read(addr, self.latch.on(latch::CARD_NORMAL));
            trace.point(Lane::System, cycle, "card", || {
                format!("card byte ${:03X} read: ${:02X}", Card::offset(addr), v as u8)
            });
            return v;
        }
        self.registers(addr).unwrap_or_else(|| {
            let why = match addr {
                0x00_0000..=0x0F_FFFF => "past the P ROM's end",
                0x20_0000..=0x2F_FFFF => "the P ROM has no banks",
                0xD0_0000..=0xDF_FFFF => "backup RAM is the MVS's",
                _ => "nothing answers there",
            };
            self.unmapped(kind, addr, why);
            self.open_bus
        })
    }

    fn write(&mut self, addr: u32, byte: bool, value: u16, trace: &mut Trace, cycle: u64) {
        // the 68000 puts a byte on both halves of the bus
        let word = if byte { (value & 0xFF) * 0x0101 } else { value };
        let low = word as u8;
        // the odd half carries data: an odd byte, or a word
        let odd = !byte || addr & 1 == 1;
        match addr {
            // the ROMs ignore writes
            0x00_0000..=0x0F_FFFF | 0xC0_0000..=0xCF_FFFF => {}
            0x10_0000..=0x1F_FFFF if byte => self.ram.write8(addr as usize & (RAM_SIZE - 1), low),
            0x10_0000..=0x1F_FFFF => set_be16(&mut self.ram, addr as usize & (RAM_SIZE - 1), word),
            0x20_0000..=0x2F_FFFF => {
                if self.cart.banks() == 0 {
                    return self.unmapped(Kind::Write, addr, "the P ROM has no banks");
                }
                // the latch is on the odd half
                if !odd {
                    return;
                }
                self.cart.select(low);
                let bank = self.cart.bank;
                self.happened.bank = Some(bank);
                trace.point(Lane::System, cycle, "bank", || {
                    format!("P ROM bank {}: ${:06X} at $200000", bank + 1, (1 + bank as u32) << 20)
                });
            }
            0x30_0000..=0x31_FFFF if odd && addr & 0x80 == 0 => self.watchdog = 0,
            0x32_0000..=0x33_FFFF if !byte || addr & 1 == 0 => self.send_command((word >> 8) as u8, trace, cycle),
            0x38_0000..=0x39_FFFF if odd && addr & 0xF0 == 0x50 && self.mvs() => {
                if let Some(c) = self.rtc.pins(low & 1 != 0, low & 2 != 0, low & 4 != 0) {
                    trace.point(Lane::System, cycle, "clock", || {
                        format!("the clock takes command {c}: {}", upd4990a::COMMANDS[c as usize])
                    });
                }
            }
            0x38_0000..=0x39_FFFF if odd => {
                if let Some(text) = self.io.write(addr, low, &self.opts) {
                    trace.point(Lane::System, cycle, "output", || text);
                }
            }
            0x3A_0000..=0x3B_FFFF if odd => {
                let n = self.latch.write(addr);
                self.happened.latch = Some(n);
                trace.point(Lane::System, cycle, "latch", || {
                    format!("REG_{}: {}", latch::NAMES[n as usize], latch::effect(n))
                });
            }
            0x3C_0000..=0x3D_FFFF if !byte || addr & 1 == 0 => self.lspc.write(addr, word, trace, cycle),
            0x30_0000..=0x35_FFFF | 0x38_0000..=0x3D_FFFF => {}
            0x40_0000..=0x7F_FFFF => {
                // the two halves' write lines are tied together
                let at = self.palette_index(addr);
                set_be16(&mut self.lspc.palette, at, word);
                let snow = self.lspc.in_picture();
                trace.point(Lane::Video, cycle, if snow { "snow" } else { "palette" }, || {
                    let (bank, index) = (at >> 13, at >> 1 & 0xFFF);
                    let when = if snow { " (during the picture: snow on a console)" } else { "" };
                    format!("palette {} colour {} of bank {bank} = ${word:04X}{when}", index >> 4, index & 15)
                });
            }
            0x80_0000..=0xBF_FFFF if !byte || addr & 1 == 0 => {
                let (at, card) = (Card::offset(addr), &mut self.card);
                let why = match () {
                    _ if !card.inserted => ": no card in the slot",
                    _ if !self.latch.on(latch::CARD_NORMAL) => ": the card's registers are selected",
                    _ if !self.latch.card_unlocked() => ": the card is locked",
                    _ if card.protected => ": the card is write-protected",
                    _ => {
                        card.mem.write8(at, low);
                        ""
                    }
                };
                trace.point(Lane::System, cycle, if why.is_empty() { "card" } else { "locked" }, || {
                    format!("card byte ${at:03X} written: ${low:02X}{why}")
                });
            }
            0x80_0000..=0xBF_FFFF => {}
            0xD0_0000..=0xDF_FFFF if self.mvs() => {
                if !self.latch.on(latch::SRAM_UNLOCK) {
                    trace
                        .point(Lane::System, cycle, "locked", || format!("write to ${addr:06X}: backup RAM is locked"));
                } else if byte {
                    self.backup.write8(addr as usize & (BACKUP_SIZE - 1), low);
                } else {
                    set_be16(&mut self.backup, addr as usize & (BACKUP_SIZE - 1), word);
                }
            }
            0xD0_0000..=0xDF_FFFF => self.unmapped(Kind::Write, addr, "backup RAM is the MVS's"),
            _ => self.unmapped(Kind::Write, addr, "nothing answers there"),
        }
    }

    /// The wait clocks of an address, and why.
    fn waits(addr: u32) -> (u8, &'static str) {
        match addr {
            0x00_0000..=0x0F_FFFF => (P1_WAIT, P_ROM),
            0x20_0000..=0x2F_FFFF => (P2_WAIT, P2_ROM),
            0x80_0000..=0xBF_FFFF => (CARD_WAIT, MEMORY_CARD),
            _ => (0, ""),
        }
    }
}

impl CpuBus for System {
    fn access(&mut self, a: &Access, trace: &mut Trace, cycle: u64) -> Reply {
        let addr = a.addr & 0xFF_FFFF;
        let (waits, cause) = if a.kind == Kind::Iack { (IACK_VPA_WAIT, VPA) } else { Self::waits(addr) };
        if self.waited < waits {
            self.waited += 1;
            return Reply::Wait(cause);
        }
        self.waited = 0;
        let range = Some((addr, if a.byte { addr } else { addr + 1 }));
        match a.kind {
            // every interrupt is autovectored, and stays asserted until REG_IRQACK
            Kind::Iack => {
                let level = a.addr >> 1 & 7;
                trace.point(Lane::Irq, cycle, "iack", || format!("level {level} taken"));
                Reply::Ready(0xFFFF)
            }
            Kind::Write => {
                self.happened.write = range;
                self.write(addr, a.byte, a.value, trace, cycle);
                Reply::Ready(a.value)
            }
            kind => {
                if kind == Kind::Read {
                    self.happened.read = range;
                }
                let word = self.read_word(kind, addr, a.byte, trace, cycle);
                self.open_bus = word;
                Reply::Ready(match (a.byte, addr & 1) {
                    (false, _) => word,
                    (true, 0) => word >> 8,
                    _ => word & 0xFF,
                })
            }
        }
    }

    fn ipl(&self) -> u8 {
        self.lspc.ipl()
    }

    fn bus_requested(&self) -> bool {
        false
    }

    fn peek(&self, addr: u32) -> Option<u16> {
        Some(u16::from_be_bytes([self.peek8(addr), self.peek8(addr.wrapping_add(1))]))
    }
}

impl Component for System {
    /// The ROMs never change and the memories are kept as pages.
    fn save(&self, w: &mut Writer) {
        self.cart.save(w);
        w.u8(self.latch.bits);
        self.io.save(w);
        self.lspc.save(w);
        self.z80.save(w);
        self.ym.save(w);
        w.u16(self.open_bus);
        w.u8(self.waited);
        w.u64(self.watchdog);
        self.card.save(w);
        self.rtc.save(w);
        w.u32(self.rtc_phase);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cart.restore(r);
        self.latch.bits = r.u8();
        self.io.restore(r);
        self.lspc.restore(r);
        self.z80.restore(r);
        self.ym.restore(r);
        self.sample = None;
        self.open_bus = r.u16();
        self.waited = r.u8();
        self.watchdog = r.u64();
        self.card.restore(r);
        self.rtc.restore(r);
        self.rtc_phase = r.u32();
        self.happened = Happened::default();
    }
}
