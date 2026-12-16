//! The cartridge: its header, its memories and the mapper that banks them (after the NESdev wiki's
//! "INES", "NES 2.0", "NROM", "MMC1", "UxROM" and "CNROM").
//!
//! **The header.** An iNES file starts with "NES" $1A, the PRG ROM size in 16 KB units (byte 4), the
//! CHR ROM size in 8 KB units (byte 5, 0 for CHR RAM), the flags 6 (bit 0 vertical mirroring, bit 1
//! battery, bit 2 a 512-byte trainer before PRG, bit 3 four-screen VRAM, bits 4-7 the mapper's low
//! nibble) and 7 (bits 4-7 its high nibble). NES 2.0 (bits 2-3 of byte 7 = 2) adds the mapper's bits
//! 8-11 and the submapper (byte 8), the sizes' high nibbles (byte 9, with an exponent form when the
//! nibble is $F) and the CHR RAM size (byte 11). A header that is neither NES 2.0 nor clean iNES 1.0
//! (bits 2-3 of byte 7 set, or junk in bytes 12-15: an old dumper's signature) has its byte 7
//! ignored, as the wiki advises.
//!
//! **The memories.** PRG ROM is at $8000-$FFFF through the mapper; 8 KB of PRG RAM is at
//! $6000-$7FFF on every cartridge (the battery is ignored: nothing is kept between runs); CHR ROM, or
//! CHR RAM (8 KB unless an NES 2.0 header says otherwise), is the PPU's $0000-$1FFF.
//!
//! **The mappers.**
//! - 0, NROM: 16 or 32 KB of PRG (16 KB mirrored at $C000), 8 KB of CHR, no registers.
//! - 1, MMC1: a 5-bit serial port at $8000-$FFFF. A write with bit 7 set clears the shift register
//!   and sets the control register's PRG mode to 3; otherwise bit 0 shifts in, low bit first, and
//!   the fifth write stores the five bits in the register its address's bits 14-13 select: control
//!   (mirroring, PRG mode, CHR mode), CHR bank 0, CHR bank 1, PRG bank. Writes on consecutive CPU
//!   cycles (the two writes of a read-modify-write instruction) are ignored after the first, a bit
//!   7 reset excepted, so the mapper needs each write's cycle. PRG bank bit 4 disables PRG RAM (the
//!   MMC1B). With more than 256 KB of PRG (SUROM), CHR bank 0's bit 4 selects the 256 KB half.
//!   On the board it is the CHR bank register the PPU's A12 selects (bank 1 while the PPU reads
//!   $1000-$1FFF in 4 KB CHR mode); here it is always bank 0's: a simplification, as SUROM games
//!   (8 KB CHR RAM) write the same outer bit to both registers.
//! - 2, UxROM: a write to $8000-$FFFF selects the 16 KB bank at $8000; $C000 is the last bank.
//! - 3, CNROM: a write to $8000-$FFFF selects the 8 KB CHR bank.
//!
//! Bus conflicts (the CPU's byte ANDed with the ROM's on boards without a write enable, some UxROM
//! and CNROM) are not emulated: programs that care write a byte equal to the ROM's.

use crate::{Component, PagedMem, Reader, Writer};

/// How the PPU's four nametables ($2000, $2400, $2800, $2C00) map onto VRAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirroring {
    /// $2000 = $2400, $2800 = $2C00 (vertical scrolling games): VRAM A10 is PPU A11.
    Horizontal,
    /// $2000 = $2800, $2400 = $2C00 (horizontal scrolling games): VRAM A10 is PPU A10.
    Vertical,
    /// All four are VRAM's first 1 KB.
    SingleA,
    /// All four are VRAM's second 1 KB.
    SingleB,
    /// Four separate nametables: the cartridge adds 2 KB to the console's 2 KB.
    FourScreen,
}

impl Mirroring {
    /// The VRAM offset of a nametable address ($2000-$3EFF).
    pub fn vram(self, addr: u16) -> usize {
        let table = (addr >> 10) & 3;
        let page = match self {
            Mirroring::Horizontal => table >> 1,
            Mirroring::Vertical => table & 1,
            Mirroring::SingleA => 0,
            Mirroring::SingleB => 1,
            Mirroring::FourScreen => table,
        };
        (page as usize) << 10 | (addr & 0x3FF) as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Mirroring::Horizontal => "horizontal",
            Mirroring::Vertical => "vertical",
            Mirroring::SingleA => "single A",
            Mirroring::SingleB => "single B",
            Mirroring::FourScreen => "four-screen",
        }
    }

    fn index(self) -> u8 {
        self as u8
    }

    fn from_index(i: u8) -> Mirroring {
        match i {
            0 => Mirroring::Horizontal,
            1 => Mirroring::Vertical,
            2 => Mirroring::SingleA,
            3 => Mirroring::SingleB,
            _ => Mirroring::FourScreen,
        }
    }
}

/// A cycle number no write has: the MMC1 has seen no write yet.
const NEVER: u64 = u64::MAX;

/// The mapper and its registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mapper {
    /// Mapper 0: no registers.
    Nrom,
    /// Mapper 1.
    Mmc1 {
        /// The serial port's bits so far, the first in bit 0.
        shift: u8,
        /// How many bits it holds (0-4).
        count: u8,
        /// CPPMM: CHR mode, PRG mode, mirroring.
        control: u8,
        chr0: u8,
        chr1: u8,
        /// RPPPP: PRG RAM disable, the 16 KB bank.
        prg: u8,
        /// The CPU cycle of the last write to $8000-$FFFF (`NEVER` before the first).
        last_write: u64,
    },
    /// Mapper 2: the 16 KB bank at $8000.
    Uxrom { bank: u8 },
    /// Mapper 3: the 8 KB CHR bank.
    Cnrom { bank: u8 },
}

/// A cartridge: the ROMs, the RAMs and the mapper.
#[derive(Clone)]
pub struct Cartridge {
    pub mapper: Mapper,
    /// The iNES mapper number and, for NES 2.0, the submapper.
    pub number: u16,
    pub submapper: u8,
    pub prg: Vec<u8>,
    /// CHR ROM; empty when the cartridge has CHR RAM.
    pub chr_rom: Vec<u8>,
    /// CHR RAM; empty (no pages) when the cartridge has CHR ROM.
    pub chr_ram: PagedMem,
    /// 8 KB at $6000-$7FFF.
    pub prg_ram: PagedMem,
    /// The header's mirroring (the MMC1 sets its own).
    pub header_mirroring: Mirroring,
}

const KB: usize = 1024;

/// The largest ROM size taken: the plain NES 2.0 form's largest PRG (4095 × 16 KB, just under 64
/// MB). The exponent form can say far more (up to 2^63 × 7), which no file holds.
const MAX_ROM: u64 = 64 << 20;

/// A size from NES 2.0's byte 9 nibble `msb` and the iNES byte `lsb`, in `unit` bytes, with the
/// exponent-multiplier form when the nibble is $F; None if it is over `MAX_ROM`. Computed in u64,
/// so a 32-bit target (WASM) can't overflow on a bad header.
fn rom_size(lsb: u8, msb: u8, unit: u64, nes2: bool) -> Option<usize> {
    let size = if !nes2 {
        lsb as u64 * unit
    } else if msb == 0xF {
        let (e, m) = (lsb >> 2, lsb & 3);
        1u64.checked_shl(e as u32)?.checked_mul(m as u64 * 2 + 1)?
    } else {
        ((msb as u64) << 8 | lsb as u64) * unit
    };
    (size <= MAX_ROM).then_some(size as usize)
}

impl Cartridge {
    /// Reads an iNES or NES 2.0 file.
    pub fn from_ines(rom: &[u8]) -> Result<Cartridge, String> {
        if rom.len() < 16 || &rom[0..4] != b"NES\x1A" {
            return Err("not an iNES file: it doesn't start with \"NES\" $1A".into());
        }
        let h = &rom[..16];
        let nes2 = h[7] & 0x0C == 0x08;
        let junk = !nes2 && (h[7] & 0x0C != 0 || h[12..16].iter().any(|&b| b != 0));
        let flags7 = if junk { 0 } else { h[7] };
        let mut number = (h[6] >> 4) as u16 | (flags7 & 0xF0) as u16;
        let mut submapper = 0;
        if nes2 {
            number |= ((h[8] & 0x0F) as u16) << 8;
            submapper = h[8] >> 4;
        }
        let too_large = || format!("the header's ROM sizes are over {} MB", MAX_ROM >> 20);
        let prg_len = rom_size(h[4], h[9] & 0x0F, 16 * KB as u64, nes2).ok_or_else(too_large)?;
        let chr_len = rom_size(h[5], h[9] >> 4, 8 * KB as u64, nes2).ok_or_else(too_large)?;
        if prg_len == 0 {
            return Err("the header gives no PRG ROM".into());
        }
        let trainer = h[6] & 0x04 != 0;
        let start = 16 + if trainer { 512 } else { 0 };
        let need = start + prg_len + chr_len;
        if rom.len() < need {
            return Err(format!(
                "the header gives {} KB of PRG and {} KB of CHR, but the file is {} bytes ({need} needed)",
                prg_len / KB,
                chr_len / KB,
                rom.len()
            ));
        }
        let header_mirroring = if h[6] & 0x08 != 0 {
            Mirroring::FourScreen
        } else if h[6] & 0x01 != 0 {
            Mirroring::Vertical
        } else {
            Mirroring::Horizontal
        };
        let chr_ram_len = match (chr_len, nes2, h[11] & 0x0F) {
            (0, true, n) if n > 0 => 64 << n,
            (0, _, _) => 8 * KB,
            _ => 0,
        };
        let mapper = match number {
            0 => Mapper::Nrom,
            1 => Mapper::Mmc1 { shift: 0, count: 0, control: 0x0C, chr0: 0, chr1: 0, prg: 0, last_write: NEVER },
            2 => Mapper::Uxrom { bank: 0 },
            3 => Mapper::Cnrom { bank: 0 },
            n => return Err(format!("mapper {n} is not emulated (mappers 0 to 3 are)")),
        };
        let mut prg_ram = PagedMem::new(8 * KB);
        if trainer {
            prg_ram.write_slice(0x1000, &rom[16..16 + 512]);
        }
        Ok(Cartridge {
            mapper,
            number,
            submapper,
            prg: rom[start..start + prg_len].to_vec(),
            chr_rom: rom[start + prg_len..start + prg_len + chr_len].to_vec(),
            chr_ram: PagedMem::new(chr_ram_len),
            prg_ram,
            header_mirroring,
        })
    }

    /// The nametable arrangement now.
    pub fn mirroring(&self) -> Mirroring {
        match self.mapper {
            Mapper::Mmc1 { control, .. } => match control & 3 {
                0 => Mirroring::SingleA,
                1 => Mirroring::SingleB,
                2 => Mirroring::Vertical,
                _ => Mirroring::Horizontal,
            },
            _ => self.header_mirroring,
        }
    }

    /// The offset in PRG ROM of a CPU address in $8000-$FFFF.
    fn prg_offset(&self, addr: u16) -> usize {
        let a = (addr & 0x3FFF) as usize;
        let upper = addr >= 0xC000;
        let banks = (self.prg.len() / (16 * KB)).max(1);
        let bank16 = |b: usize| (b % banks) * 16 * KB + a;
        match self.mapper {
            Mapper::Nrom | Mapper::Cnrom { .. } => (addr as usize - 0x8000) % self.prg.len(),
            Mapper::Uxrom { bank } => bank16(if upper { banks - 1 } else { bank as usize }),
            Mapper::Mmc1 { control, chr0, prg, .. } => {
                // more than 256 KB: CHR bank 0's bit 4 picks the 256 KB half, the fixed bank's too
                let inner = banks.min(16);
                let outer = if banks > 16 { ((chr0 as usize >> 4) & 1) * 16 } else { 0 };
                let b = prg as usize & 0x0F;
                let bank = match (control >> 2) & 3 {
                    0 | 1 => (b & !1) + upper as usize,
                    2 => {
                        if upper {
                            b
                        } else {
                            0
                        }
                    }
                    _ => {
                        if upper {
                            inner - 1
                        } else {
                            b
                        }
                    }
                };
                bank16(outer + bank % inner)
            }
        }
    }

    /// The offset in CHR of a PPU address in $0000-$1FFF, before wrapping to the CHR's size.
    fn chr_offset(&self, addr: u16) -> usize {
        let a = addr as usize & 0x1FFF;
        match self.mapper {
            Mapper::Nrom | Mapper::Uxrom { .. } => a,
            Mapper::Cnrom { bank } => bank as usize * 8 * KB + a,
            Mapper::Mmc1 { control, chr0, chr1, .. } => {
                if control & 0x10 == 0 {
                    (chr0 as usize & 0x1E) * 4 * KB + a
                } else if a < 0x1000 {
                    chr0 as usize * 4 * KB + a
                } else {
                    chr1 as usize * 4 * KB + (a & 0xFFF)
                }
            }
        }
    }

    fn prg_ram_enabled(&self) -> bool {
        !matches!(self.mapper, Mapper::Mmc1 { prg, .. } if prg & 0x10 != 0)
    }

    /// A CPU read in $4020-$FFFF; None where nothing answers (open bus).
    pub fn cpu_read(&self, addr: u16) -> Option<u8> {
        match addr {
            0x6000..=0x7FFF if self.prg_ram_enabled() => Some(self.prg_ram.read8(addr as usize & 0x1FFF)),
            0x8000..=0xFFFF => Some(self.prg[self.prg_offset(addr)]),
            _ => None,
        }
    }

    /// A CPU write in $4020-$FFFF in CPU cycle `cycle`; true if it changed a bank or the mirroring.
    pub fn cpu_write(&mut self, addr: u16, v: u8, cycle: u64) -> bool {
        match addr {
            0x6000..=0x7FFF => {
                if self.prg_ram_enabled() {
                    self.prg_ram.write8(addr as usize & 0x1FFF, v);
                }
                false
            }
            0x8000..=0xFFFF => self.mapper.write(addr, v, cycle),
            _ => false,
        }
    }

    /// A PPU read in $0000-$1FFF.
    pub fn ppu_read(&self, addr: u16) -> u8 {
        let a = self.chr_offset(addr);
        if self.chr_rom.is_empty() {
            self.chr_ram.read8(a % self.chr_ram.len())
        } else {
            self.chr_rom[a % self.chr_rom.len()]
        }
    }

    /// A PPU write in $0000-$1FFF: CHR RAM takes it, CHR ROM doesn't.
    pub fn ppu_write(&mut self, addr: u16, v: u8) {
        if self.chr_rom.is_empty() {
            let a = self.chr_offset(addr) % self.chr_ram.len();
            self.chr_ram.write8(a, v);
        }
    }

    /// The memories the snapshots keep: PRG RAM, and CHR RAM if there is some.
    pub fn memories(&self) -> Vec<&PagedMem> {
        let mut m = vec![&self.prg_ram];
        if !self.chr_ram.is_empty() {
            m.push(&self.chr_ram);
        }
        m
    }

    pub fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        let mut m = vec![&mut self.prg_ram];
        if !self.chr_ram.is_empty() {
            m.push(&mut self.chr_ram);
        }
        m
    }
}

impl Mapper {
    /// A write to $8000-$FFFF; true if it changed a bank or the mirroring.
    fn write(&mut self, addr: u16, v: u8, cycle: u64) -> bool {
        match self {
            Mapper::Nrom => false,
            Mapper::Uxrom { bank } | Mapper::Cnrom { bank } => {
                *bank = v;
                true
            }
            Mapper::Mmc1 { shift, count, control, chr0, chr1, prg, last_write } => {
                let consecutive = *last_write != NEVER && cycle == last_write.wrapping_add(1);
                *last_write = cycle;
                if v & 0x80 != 0 {
                    (*shift, *count) = (0, 0);
                    *control |= 0x0C;
                    return true;
                }
                if consecutive {
                    return false;
                }
                *shift |= (v & 1) << *count;
                *count += 1;
                if *count < 5 {
                    return false;
                }
                let value = *shift;
                (*shift, *count) = (0, 0);
                match (addr >> 13) & 3 {
                    0 => *control = value,
                    1 => *chr0 = value,
                    2 => *chr1 = value,
                    _ => *prg = value,
                }
                true
            }
        }
    }

    /// The mapper's registers, for the panels and the lanes.
    pub fn describe(&self) -> String {
        match *self {
            Mapper::Nrom => "NROM".into(),
            Mapper::Mmc1 { control, chr0, chr1, prg, shift, count, .. } => format!(
                "MMC1 control {control:02X} CHR {chr0:02X} {chr1:02X} PRG {prg:02X} shift {shift:02X} ({count} bits)"
            ),
            Mapper::Uxrom { bank } => format!("UxROM bank {bank:02X}"),
            Mapper::Cnrom { bank } => format!("CNROM CHR bank {bank:02X}"),
        }
    }
}

impl Component for Cartridge {
    fn save(&self, w: &mut Writer) {
        w.u8(self.header_mirroring.index());
        match self.mapper {
            Mapper::Nrom => w.u8(0),
            Mapper::Mmc1 { shift, count, control, chr0, chr1, prg, last_write } => {
                w.u8(1);
                for b in [shift, count, control, chr0, chr1, prg] {
                    w.u8(b);
                }
                w.u64(last_write);
            }
            Mapper::Uxrom { bank } => {
                w.u8(2);
                w.u8(bank);
            }
            Mapper::Cnrom { bank } => {
                w.u8(3);
                w.u8(bank);
            }
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        self.header_mirroring = Mirroring::from_index(r.u8());
        self.mapper = match r.u8() {
            0 => Mapper::Nrom,
            1 => Mapper::Mmc1 {
                shift: r.u8(),
                count: r.u8(),
                control: r.u8(),
                chr0: r.u8(),
                chr1: r.u8(),
                prg: r.u8(),
                last_write: r.u64(),
            },
            2 => Mapper::Uxrom { bank: r.u8() },
            3 => Mapper::Cnrom { bank: r.u8() },
            m => unreachable!("mapper {m} in a snapshot"),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An iNES 1.0 file: `prg` 16 KB banks (each filled with its number), `chr` 8 KB banks, the
    /// mapper and flags 6's low nibble.
    pub(crate) fn ines(mapper: u8, prg: usize, chr: usize, flags6: u8) -> Vec<u8> {
        let mut f = b"NES\x1A".to_vec();
        f.extend_from_slice(&[prg as u8, chr as u8, (mapper << 4) | flags6, mapper & 0xF0]);
        f.resize(16, 0);
        for b in 0..prg {
            f.extend(std::iter::repeat_n(b as u8, 16 * KB));
        }
        for b in 0..chr {
            f.extend(std::iter::repeat_n(0x80 | b as u8, 8 * KB));
        }
        f
    }

    #[test]
    fn the_header_gives_the_sizes_the_mapper_and_the_mirroring() {
        let c = Cartridge::from_ines(&ines(2, 8, 0, 1)).unwrap();
        assert_eq!((c.number, c.prg.len(), c.chr_rom.len(), c.chr_ram.len()), (2, 128 * KB, 0, 8 * KB));
        assert_eq!(c.mirroring(), Mirroring::Vertical);
        let c = Cartridge::from_ines(&ines(0, 1, 1, 8)).unwrap();
        assert_eq!(c.mirroring(), Mirroring::FourScreen);
        assert!(c.chr_ram.is_empty());
        assert!(Cartridge::from_ines(b"NES\x1A\x01").is_err());
        assert!(Cartridge::from_ines(&ines(4, 2, 1, 0)).err().unwrap().contains("mapper 4"));
        let mut short = ines(0, 2, 1, 0);
        short.truncate(20_000);
        assert!(Cartridge::from_ines(&short).is_err());
    }

    #[test]
    fn nes2_sizes_too_large_are_refused() {
        for (byte4, nibble) in [(0xFC, 0x0F), (0xFF, 0x0F), (0x04, 0x0F)] {
            let mut f = ines(0, 1, 1, 0);
            f[7] |= 0x08;
            (f[4], f[9]) = (byte4, nibble);
            let e = Cartridge::from_ines(&f).err();
            if byte4 == 0x04 {
                // 2^1 × 1 = 2 bytes of PRG: small, and the file is long enough
                assert!(e.is_none(), "{e:?}");
            } else {
                assert!(e.unwrap().contains("over 64 MB"));
            }
        }
        // the plain form's largest: 4095 × 16 KB, refused only for the file's length
        let mut f = ines(0, 1, 1, 0);
        f[7] |= 0x08;
        (f[4], f[9]) = (0xFF, 0x0E);
        assert!(Cartridge::from_ines(&f).err().unwrap().contains("needed"));
    }

    #[test]
    fn nes2_headers_and_old_junk_in_bytes_12_to_15() {
        // NES 2.0: mapper 3 with bits 8-11 0, submapper 2
        let mut f = ines(3, 2, 1, 0);
        f[7] |= 0x08;
        f[8] = 0x20;
        let c = Cartridge::from_ines(&f).unwrap();
        assert_eq!((c.number, c.submapper), (3, 2));
        // iNES 1.0 with "DiskDude!" over byte 7 and on: byte 7's mapper nibble is ignored
        let mut f = ines(1, 2, 1, 0);
        f[7..16].copy_from_slice(b"DiskDude!");
        assert_eq!(Cartridge::from_ines(&f).unwrap().number, 1);
    }

    #[test]
    fn nrom_mirrors_16_kb_at_c000() {
        let c = Cartridge::from_ines(&ines(0, 1, 1, 0)).unwrap();
        assert_eq!(c.prg_offset(0x8000), 0);
        assert_eq!(c.prg_offset(0xC123), 0x0123);
        assert_eq!(c.ppu_read(0x1FFF), 0x80);
    }

    #[test]
    fn uxrom_switches_8000_and_fixes_the_last_bank() {
        let mut c = Cartridge::from_ines(&ines(2, 8, 0, 0)).unwrap();
        c.cpu_write(0x8000, 5, 10);
        assert_eq!(c.cpu_read(0x8000), Some(5));
        assert_eq!(c.cpu_read(0xFFFF), Some(7));
    }

    #[test]
    fn cnrom_switches_chr() {
        let mut c = Cartridge::from_ines(&ines(3, 2, 4, 0)).unwrap();
        c.cpu_write(0xFFFF, 2, 10);
        assert_eq!(c.ppu_read(0x0000), 0x82);
    }

    /// Five serial writes of `value` to `addr` on cycles 10 apart.
    fn mmc1_store(c: &mut Cartridge, addr: u16, value: u8, cycle: &mut u64) {
        for i in 0..5 {
            c.cpu_write(addr, value >> i & 1, *cycle);
            *cycle += 10;
        }
    }

    #[test]
    fn mmc1_serial_writes_switch_prg_in_its_modes() {
        let mut c = Cartridge::from_ines(&ines(1, 8, 2, 0)).unwrap();
        let mut cycle = 100;
        // power-on: PRG mode 3, the last bank at $C000
        assert_eq!(c.cpu_read(0xC000), Some(7));
        mmc1_store(&mut c, 0xE000, 3, &mut cycle);
        assert_eq!((c.cpu_read(0x8000), c.cpu_read(0xC000)), (Some(3), Some(7)));
        // mode 2: the first bank at $8000, the bank at $C000
        mmc1_store(&mut c, 0x8000, 0b01000, &mut cycle);
        assert_eq!((c.cpu_read(0x8000), c.cpu_read(0xC000)), (Some(0), Some(3)));
        assert_eq!(c.mirroring(), Mirroring::SingleA);
        // mode 0: 32 KB, the bank's low bit ignored
        mmc1_store(&mut c, 0x8000, 0b00011, &mut cycle);
        assert_eq!((c.cpu_read(0x8000), c.cpu_read(0xC000)), (Some(2), Some(3)));
        assert_eq!(c.mirroring(), Mirroring::Horizontal);
        // a reset write: back to mode 3, the shift register cleared mid-way
        c.cpu_write(0x8000, 1, cycle);
        c.cpu_write(0x8000, 0x80, cycle + 10);
        assert_eq!(c.cpu_read(0xC000), Some(7));
        cycle += 20;
        mmc1_store(&mut c, 0xE000, 5, &mut cycle);
        assert_eq!(c.cpu_read(0x8000), Some(5));
    }

    #[test]
    fn mmc1_ignores_a_write_on_the_cycle_after_a_write() {
        let mut c = Cartridge::from_ines(&ines(1, 8, 2, 0)).unwrap();
        // an INC's dummy write then its write: only the first counts
        c.cpu_write(0xE000, 1, 50);
        c.cpu_write(0xE000, 0, 51);
        for (i, cycle) in (0..4).zip([60, 70, 80, 90]) {
            c.cpu_write(0xE000, [0, 1, 0, 0][i], cycle);
        }
        // bits 1, 0, 1, 0, 0 = 5
        assert_eq!(c.cpu_read(0x8000), Some(5));
        // a reset is never ignored
        c.cpu_write(0x8000, 1, 100);
        c.cpu_write(0x8000, 0x80, 101);
        assert!(matches!(c.mapper, Mapper::Mmc1 { count: 0, .. }));
    }

    #[test]
    fn mmc1_switches_chr_in_4_and_8_kb_and_disables_prg_ram() {
        let mut c = Cartridge::from_ines(&ines(1, 2, 2, 0)).unwrap();
        let mut cycle = 0;
        mmc1_store(&mut c, 0xA000, 3, &mut cycle);
        // 8 KB mode: bank 3 & !1 = 2, i.e. the second 8 KB
        assert_eq!((c.ppu_read(0x0000), c.ppu_read(0x1000)), (0x81, 0x81));
        mmc1_store(&mut c, 0x8000, 0x10, &mut cycle);
        mmc1_store(&mut c, 0xC000, 0, &mut cycle);
        assert_eq!((c.ppu_read(0x0000), c.ppu_read(0x1000)), (0x81, 0x80));
        c.cpu_write(0x6000, 0x42, cycle);
        assert_eq!(c.cpu_read(0x6000), Some(0x42));
        cycle += 10;
        mmc1_store(&mut c, 0xE000, 0x10, &mut cycle);
        assert_eq!(c.cpu_read(0x6000), None);
    }

    #[test]
    fn mirroring_maps_the_four_nametables() {
        let h: Vec<usize> = [0x2000, 0x2400, 0x2800, 0x2C00].iter().map(|&a| Mirroring::Horizontal.vram(a)).collect();
        assert_eq!(h, [0, 0, 0x400, 0x400]);
        let v: Vec<usize> = [0x2000, 0x2400, 0x2800, 0x2C00].iter().map(|&a| Mirroring::Vertical.vram(a)).collect();
        assert_eq!(v, [0, 0x400, 0, 0x400]);
        assert_eq!(Mirroring::Vertical.vram(0x3EFF), 0x6FF);
        assert_eq!(Mirroring::SingleB.vram(0x2C05), 0x405);
    }
}
