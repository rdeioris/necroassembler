//! SPU stub: every register is stored (1F801C00h-1F801FFFh, 16-bit), key on and key off are
//! reported per voice, and sound RAM (512 KB) is written and read by manual transfers (address
//! 1DA6h in 8-byte units, data FIFO 1DA8h) and by DMA 4. It makes no sound. SPUSTAT's low 6 bits
//! follow SPUCNT at once. Voice n's registers are at n*16: pitch at +4, start address / 8 at +6.

use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub struct Spu {
    pub regs: Vec<u16>,
    pub ram: PagedMem,
    addr: u32,
}

impl Spu {
    pub fn new() -> Spu {
        Spu { regs: vec![0; 512], ram: PagedMem::new(512 * 1024), addr: 0 }
    }

    pub fn read(&self, off: u32) -> u16 {
        match off {
            0x1AE => self.regs[0x1AA / 2] & 0x3F,
            _ => self.regs[(off as usize / 2) & 511],
        }
    }

    pub fn write(&mut self, off: u32, v: u16, c: u64, trace: &mut Trace) {
        self.regs[(off as usize / 2) & 511] = v;
        match off {
            0x188 | 0x18A | 0x18C | 0x18E => {
                let base = if off & 2 != 0 { 16 } else { 0 };
                let on = off < 0x18C;
                for b in 0..16 {
                    if v & (1 << b) != 0 {
                        let n = base + b;
                        let (pitch, start) = (self.regs[n * 8 + 2], self.regs[n * 8 + 3] as u32 * 8);
                        trace.point(Lane::Spu, c, if on { "key on" } else { "key off" }, || {
                            if on {
                                format!("key on voice {n} (pitch {pitch:X}h, start {start:05X}h)")
                            } else {
                                format!("key off voice {n}")
                            }
                        });
                    }
                }
            }
            0x1A6 => self.addr = v as u32 * 8,
            0x1A8 => {
                self.ram.write16((self.addr & 0x7_FFFE) as usize, v);
                self.addr = self.addr.wrapping_add(2);
            }
            0x1AA => trace.point(Lane::Spu, c, "control", || {
                let mode = ["off", "manual", "DMA write", "DMA read"][((v >> 4) & 3) as usize];
                format!("SPU control {v:04X}h: transfer {mode}")
            }),
            _ => {}
        }
    }

    pub fn dma_write(&mut self, w: u32) {
        for half in [w as u16, (w >> 16) as u16] {
            self.ram.write16((self.addr & 0x7_FFFE) as usize, half);
            self.addr = self.addr.wrapping_add(2);
        }
    }

    pub fn dma_read(&mut self) -> u32 {
        let lo = self.ram.read16((self.addr & 0x7_FFFE) as usize) as u32;
        let hi = self.ram.read16((self.addr.wrapping_add(2) & 0x7_FFFE) as usize) as u32;
        self.addr = self.addr.wrapping_add(4);
        lo | hi << 16
    }
}

impl Component for Spu {
    fn save(&self, w: &mut Writer) {
        self.regs.iter().for_each(|&v| w.u16(v));
        w.u32(self.addr);
    }
    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.regs {
            *v = r.u16();
        }
        self.addr = r.u32();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn key_on_names_voices_and_transfers_reach_sound_ram() {
        let mut s = Spu::new();
        let mut t = Trace::on();
        s.write(3 * 16 + 4, 0x1000, 0, &mut t); // voice 3 pitch
        s.write(3 * 16 + 6, 0x0202, 0, &mut t); // voice 3 start address / 8
        s.write(0x188, 1 << 3, 1, &mut t);
        assert_eq!(t.points.last().unwrap().text, "key on voice 3 (pitch 1000h, start 01010h)");
        s.write(0x1A6, 0x0200, 2, &mut t); // transfer address / 8
        s.write(0x1A8, 0xBEEF, 2, &mut t);
        assert_eq!(s.ram.read16(0x1000), 0xBEEF);
        s.write(0x1AA, 0x0020, 3, &mut t);
        assert_eq!(s.read(0x1AE) & 0x3F, 0x20, "SPUSTAT follows SPUCNT");
    }
}
