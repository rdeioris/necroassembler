//! Drops instructions that the choice of registers made pointless.

use super::ins::*;

pub fn tidy(code: &mut Code) {
    for b in &mut code.blocks {
        let old = std::mem::take(&mut b.ins);
        let mut new: Vec<Ins> = Vec::with_capacity(old.len());
        for (i, ins) in old.iter().enumerate() {
            let mut ins = ins.clone();
            let last = new.last();
            // a value put on the stack and read back at once
            if let (Kind::Move, Some(l), Ea::Mem(Mem { base: Base::Spill(_), .. })) = (&ins.kind, last, ins.src) {
                if l.kind == Kind::Move && l.dst == ins.src && l.width == ins.width && l.src.reg().is_some() {
                    ins.src = l.src;
                }
            }
            match ins.kind {
                Kind::Move if ins.src == ins.dst && ins.src.reg().is_some() => continue,
                // straight back where it came from
                Kind::Move
                    if last.is_some_and(|l| {
                        is_copy(l) && l.src == ins.dst && l.dst == ins.src && l.width >= ins.width
                    }) =>
                {
                    continue;
                }
                Kind::Lea if same_address(&ins) => continue,
                Kind::Tst => {
                    // Mi, Pl, Eq and Ne need only the sign and zero; the others that no overflow is left
                    let next = old.get(i + 1).map(|n| n.kind.clone());
                    let cc = match (next, b.end) {
                        (Some(Kind::Set(cc)), _) => Some(cc),
                        (None, End::Branch { cc, .. }) => Some(cc),
                        _ => None,
                    };
                    let simple = matches!(cc, Some(Cc::Eq | Cc::Ne | Cc::Mi | Cc::Pl));
                    if cc.is_some() && last.is_some_and(|l| l.width == ins.width && sets_flags(l, ins.dst, simple)) {
                        continue;
                    }
                }
                _ => {}
            }
            new.push(ins);
        }
        b.ins = new;
    }
}

/// True if an instruction leaves the flags as testing `ea` would. If `simple`, only the sign and zero
/// matter.
fn sets_flags(l: &Ins, ea: Ea, simple: bool) -> bool {
    // reading memory again may be what the program asks for
    if l.dst != ea || !matches!(ea, Ea::Reg(r) if r.0 < 8) {
        return false;
    }
    match l.kind {
        Kind::Move | Kind::And | Kind::Or | Kind::Eor | Kind::Not | Kind::Ext => true,
        Kind::Shl | Kind::Shr | Kind::Asr => matches!(l.src, Ea::Imm(_)),
        Kind::Add | Kind::Sub | Kind::Neg => simple,
        _ => false,
    }
}

/// `lea (a0),a0`
fn same_address(ins: &Ins) -> bool {
    match (ins.src, ins.dst) {
        (Ea::Mem(Mem { base: Base::Reg(a), index: None, offset: 0 }), Ea::Reg(b)) => a == b,
        _ => false,
    }
}

/// From one register to another.
fn is_copy(l: &Ins) -> bool {
    l.kind == Kind::Move && l.src.reg().is_some() && l.dst.reg().is_some()
}
