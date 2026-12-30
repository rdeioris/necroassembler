//! The Neo Geo as the debugger's session sees it.
//!
//! **Line keys.** Code in the P ROM's banks shares its addresses, so a line of the ROM is keyed by its offset
//! in the P ROM (the listing's `offset`: P comes first there), and code assembled to run in work RAM by
//! [`RAM_KEY`] | its address in the first 64 KB. The machine makes the key of the instruction it shows from
//! where its opcode is (`key_of`), so `line_key` is the identity.

use super::breakpoint::Breakpoint;
use super::lspc::FRAME_BYTES;
use super::NeoGeo;
use crate::session::Line;
use crate::{Debuggable, Lane};

/// The keys of code in work RAM: this | its address, $100000-$10FFFF.
pub const RAM_KEY: u32 = 0x0100_0000;

impl NeoGeo {
    /// The line key of the code at `pc`: none in the system ROM.
    pub fn key_of(&self, pc: u32) -> Option<u32> {
        let pc = pc & 0xFF_FFFF;
        if (0x10_0000..=0x1F_FFFF).contains(&pc) {
            return Some(RAM_KEY | 0x10_0000 | pc & 0xFFFF);
        }
        self.sys.cart.offset(pc).map(|o| o as u32)
    }
}

impl Debuggable for NeoGeo {
    const TARGET: &'static str = "neogeo";
    const CODE_STEP: u32 = 2;
    const SNAPSHOT_EVERY: u64 = 100_000;
    const EVENTS_MAX: u64 = 500_000;
    const FIND_BUDGET: u64 = crate::timeline::FIND_BUDGET;
    const SAMPLE_CYCLES: u64 = super::timing::TICKS_PER_SAMPLE as u64;
    /// The largest read: 1 MB, a bank of the P ROM or as much of the C ROM.
    const MEMORY_MAX: u32 = 0x10_0000;
    fn lanes() -> Vec<Lane> {
        super::lanes()
    }
    fn line_key(key: u32) -> u32 {
        key
    }
    fn listing_key(l: &Line, k: u32) -> u32 {
        let addr = l.address + k;
        if (0x10_0000..=0x10_FFFF).contains(&addr) {
            RAM_KEY | addr
        } else {
            l.offset + k
        }
    }
    /// "cpu" is the 68000's 24 bits, with no side effect; "rom" the P ROM by offset; "ram" work RAM; "vram"
    /// VRAM's words, two bytes each, high byte first ($8000 at $10000); "palette" both banks; "z80" the
    /// Z80's 64 KB as it sees them; "mrom" the cartridge's sound program; "srom" and "crom" its tiles; "vrom"
    /// its samples, V1 and then V2; "backup" the MVS's RAM; "card" the memory
    /// card's bytes; "frame" the frame buffer (`lspc/render.rs`).
    fn spaces() -> &'static [&'static str] {
        &["cpu", "rom", "ram", "vram", "palette", "z80", "mrom", "srom", "crom", "vrom", "backup", "card", "frame"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        let s = &self.sys;
        let mem: &[u8] = match space {
            "rom" => &s.cart.p,
            "ram" => s.ram.bytes(),
            "vram" => s.lspc.vram.bytes(),
            "palette" => s.lspc.palette.bytes(),
            "z80" => return if a < 0x1_0000 { s.z80_peek(a as u16) } else { 0 },
            "mrom" => &s.cart.m,
            "vrom" => {
                let (v1, a) = (&s.cart.v1, a as usize);
                return v1.get(a).or_else(|| s.cart.v2.get(a - v1.len())).copied().unwrap_or(0);
            }
            "srom" => &s.cart.s,
            "crom" => &s.cart.c,
            "backup" => s.backup.bytes(),
            "card" => s.card.mem.bytes(),
            "frame" => s.lspc.frame_buffer.bytes(),
            _ => return s.peek8(a),
        };
        mem.get(a as usize).copied().unwrap_or(0)
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        NeoGeo::state_json(self, line_of)
    }
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.breakpoints = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        Ok(())
    }
}

const _: () = assert!(FRAME_BYTES <= NeoGeo::MEMORY_MAX as usize);
