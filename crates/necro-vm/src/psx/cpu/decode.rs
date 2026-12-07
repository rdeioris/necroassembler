//! MIPS I instruction fields and a disassembler in necroassembler's syntax ($t0, branch targets
//! as addresses), for the pipeline view and trace texts.

pub const REG: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "s0", "s1",
    "s2", "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp", "ra",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instr(pub u32);

impl Instr {
    pub fn op(self) -> u32 {
        self.0 >> 26
    }
    pub fn rs(self) -> usize {
        ((self.0 >> 21) & 31) as usize
    }
    pub fn rt(self) -> usize {
        ((self.0 >> 16) & 31) as usize
    }
    pub fn rd(self) -> usize {
        ((self.0 >> 11) & 31) as usize
    }
    pub fn shamt(self) -> u32 {
        (self.0 >> 6) & 31
    }
    pub fn funct(self) -> u32 {
        self.0 & 63
    }
    pub fn imm(self) -> u32 {
        self.0 & 0xFFFF
    }
    pub fn simm(self) -> u32 {
        self.0 as i16 as i32 as u32
    }
    pub fn target(self) -> u32 {
        self.0 & 0x03FF_FFFF
    }
    /// Branches and jumps: the next instruction is in a delay slot.
    pub fn is_branch(self) -> bool {
        match self.op() {
            0 => matches!(self.funct(), 8 | 9),
            1..=7 => true,
            _ => false,
        }
    }
    /// MFHI and MFLO: they wait for a multiply or divide to finish.
    pub fn is_muldiv_read(self) -> bool {
        self.op() == 0 && matches!(self.funct(), 0x10 | 0x12)
    }
    /// A GTE command (`cop2 imm25`).
    pub fn is_gte_command(self) -> bool {
        self.op() == 18 && self.0 & (1 << 25) != 0
    }
    /// GTE commands, MFC2, CFC2 and SWC2: they wait for a busy GTE before their ALU stage. MTC2,
    /// CTC2 and LWC2 too if timing::GTE_TRANSFERS_WAIT says so.
    pub fn waits_for_gte(self) -> bool {
        let transfer = crate::psx::timing::GTE_TRANSFERS_WAIT;
        match self.op() {
            18 => self.is_gte_command() || matches!(self.rs(), 0 | 2) || (transfer && matches!(self.rs(), 4 | 6)),
            0x3A => true,
            0x32 => transfer,
            _ => false,
        }
    }
}

pub fn disasm(pc: u32, w: u32) -> String {
    let i = Instr(w);
    let (rs, rt, rd) = (REG[i.rs()], REG[i.rt()], REG[i.rd()]);
    let simm = i.simm() as i32;
    let b = pc.wrapping_add(4).wrapping_add(i.simm() << 2);
    let mem = |name: &str| format!("{name} ${rt}, {simm}(${rs})");
    match i.op() {
        0 => match i.funct() {
            0 if w == 0 => "nop".into(),
            0 => format!("sll ${rd}, ${rt}, {}", i.shamt()),
            2 => format!("srl ${rd}, ${rt}, {}", i.shamt()),
            3 => format!("sra ${rd}, ${rt}, {}", i.shamt()),
            4 => format!("sllv ${rd}, ${rt}, ${rs}"),
            6 => format!("srlv ${rd}, ${rt}, ${rs}"),
            7 => format!("srav ${rd}, ${rt}, ${rs}"),
            8 => format!("jr ${rs}"),
            9 => format!("jalr ${rd}, ${rs}"),
            12 => "syscall".into(),
            13 => "break".into(),
            16 => format!("mfhi ${rd}"),
            17 => format!("mthi ${rs}"),
            18 => format!("mflo ${rd}"),
            19 => format!("mtlo ${rs}"),
            24 => format!("mult ${rs}, ${rt}"),
            25 => format!("multu ${rs}, ${rt}"),
            26 => format!("div ${rs}, ${rt}"),
            27 => format!("divu ${rs}, ${rt}"),
            f @ 32..=43 => {
                let n = ["add", "addu", "sub", "subu", "and", "or", "xor", "nor", "", "", "slt", "sltu"][(f - 32) as usize];
                if n.is_empty() { format!("reserved (special {f:02X}h)") } else { format!("{n} ${rd}, ${rs}, ${rt}") }
            }
            f => format!("reserved (special {f:02X}h)"),
        },
        1 => {
            let link = i.rt() & 0x1E == 0x10;
            let n = match (i.rt() & 1 != 0, link) {
                (false, false) => "bltz",
                (true, false) => "bgez",
                (false, true) => "bltzal",
                (true, true) => "bgezal",
            };
            format!("{n} ${rs}, 0x{b:08X}")
        }
        2 | 3 => {
            let t = (pc.wrapping_add(4) & 0xF000_0000) | (i.target() << 2);
            format!("{} 0x{t:08X}", if i.op() == 2 { "j" } else { "jal" })
        }
        4 => format!("beq ${rs}, ${rt}, 0x{b:08X}"),
        5 => format!("bne ${rs}, ${rt}, 0x{b:08X}"),
        6 => format!("blez ${rs}, 0x{b:08X}"),
        7 => format!("bgtz ${rs}, 0x{b:08X}"),
        8 => format!("addi ${rt}, ${rs}, {simm}"),
        9 => format!("addiu ${rt}, ${rs}, {simm}"),
        10 => format!("slti ${rt}, ${rs}, {simm}"),
        11 => format!("sltiu ${rt}, ${rs}, {simm}"),
        12 => format!("andi ${rt}, ${rs}, 0x{:X}", i.imm()),
        13 => format!("ori ${rt}, ${rs}, 0x{:X}", i.imm()),
        14 => format!("xori ${rt}, ${rs}, 0x{:X}", i.imm()),
        15 => format!("lui ${rt}, 0x{:X}", i.imm()),
        op @ 16..=19 => {
            let z = op - 16;
            if w & (1 << 25) != 0 {
                if z == 0 && i.funct() == 16 {
                    "rfe".into()
                } else {
                    format!("cop{z} 0x{:07X}", w & 0x1FF_FFFF)
                }
            } else {
                let n = match i.rs() {
                    0 => "mfc",
                    2 => "cfc",
                    4 => "mtc",
                    6 => "ctc",
                    _ => return format!("cop{z} 0x{:07X}", w & 0x3FF_FFFF),
                };
                format!("{n}{z} ${rt}, ${}", i.rd())
            }
        }
        0x20 => mem("lb"),
        0x21 => mem("lh"),
        0x22 => mem("lwl"),
        0x23 => mem("lw"),
        0x24 => mem("lbu"),
        0x25 => mem("lhu"),
        0x26 => mem("lwr"),
        0x28 => mem("sb"),
        0x29 => mem("sh"),
        0x2A => mem("swl"),
        0x2B => mem("sw"),
        0x2E => mem("swr"),
        op @ (0x30..=0x33 | 0x38..=0x3B) => {
            let n = if op < 0x38 { "lwc" } else { "swc" };
            format!("{n}{} ${}, {simm}(${rs})", op & 3, i.rt())
        }
        op => format!("reserved (opcode {op:02X}h)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disassembles_in_necro_syntax() {
        assert_eq!(disasm(0, 0x2508_0004), "addiu $t0, $t0, 4");
        assert_eq!(disasm(0, 0), "nop");
        assert_eq!(disasm(0, 0x0100_0008), "jr $t0");
        assert_eq!(disasm(0, 0x8C88_FFFC), "lw $t0, -4($a0)");
        assert_eq!(disasm(0x8001_0008, (5 << 26) | (4 << 21) | (5 << 16) | 0xFFFD), "bne $a0, $a1, 0x80010000");
        assert_eq!(disasm(0x8001_0100, (2 << 26) | ((0x8001_0000 >> 2) & 0x03FF_FFFF)), "j 0x80010000");
        assert_eq!(disasm(0, (16 << 26) | (8 << 16) | (12 << 11)), "mfc0 $t0, $12");
        assert_eq!(disasm(0, 0x4200_0010), "rfe");
        assert_eq!(disasm(0, 0x0000_000C), "syscall");
        assert_eq!(disasm(0, (1 << 26) | (4 << 21) | (0x11 << 16) | 1), "bgezal $a0, 0x00000008");
        assert!(disasm(0, (18 << 26) | (1 << 25) | 0x18_0001).starts_with("cop2"));
    }

    #[test]
    fn classifies() {
        assert!(Instr(0x0100_0008).is_branch());
        assert!(Instr(0x1000_FFFF).is_branch());
        assert!(!Instr(0x2508_0004).is_branch());
        assert!(Instr(0x0000_5012).is_muldiv_read()); // mflo $t2
        assert!(Instr(0x4A08_0001).is_gte_command()); // rtps
        assert!(!Instr(0x4808_7000).is_gte_command()); // mfc2 $t0, $14
        assert!(Instr(0x4A08_0001).waits_for_gte());
        assert!(Instr(0x4808_7000).waits_for_gte()); // mfc2
        assert!(Instr(0x4848_F800).waits_for_gte()); // cfc2 $t0, $31
        assert!(Instr(0xE888_0000).waits_for_gte()); // swc2 $8, 0($a0)
        assert!(!Instr(0x4888_0000).waits_for_gte()); // mtc2 $t0, $0
        assert!(!Instr(0x48C8_0000).waits_for_gte()); // ctc2 $t0, $0
        assert!(!Instr(0xC888_0000).waits_for_gte()); // lwc2 $8, 0($a0)
        assert!(!Instr(16 << 26).waits_for_gte()); // mfc0
    }
}
