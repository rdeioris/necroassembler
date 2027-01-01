//! What follows loads, branches and jumps. The CPU runs the instruction after a branch whatever it does,
//! and the one after a load still sees the old value of its register. A `nop` goes there, or another
//! instruction of the same source line, so that a breakpoint on any line still stops before all of it.
//! Reads and writes of memory keep their order.

use super::ins::{Reg, HI, LO, RA};
use necroassembler::Span;

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Plain,
    Load,
    Store,
    /// A branch or a jump, calls included.
    Jump,
    Label,
    /// An `asm` block, by number, with the register of each local it names.
    Asm {
        block: usize,
        locals: Vec<(usize, Reg)>,
        ends: Ends,
    },
}

/// What the last instruction of an `asm` block leaves to wait for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ends {
    Plain,
    Load,
    /// It reads `HI` or `LO`, which must not be worked out again yet.
    Product,
}

/// A line of the assembly: one machine instruction, or two.
#[derive(Clone, Debug)]
pub struct Line {
    pub what: What,
    pub word: &'static str,
    pub operands: String,
    pub span: Span,
    /// Sets of registers, as bits.
    pub reads: u64,
    pub writes: u64,
    /// One machine instruction.
    pub single: bool,
}

const PRODUCT: u64 = 1 << HI.0 | 1 << LO.0;

impl Line {
    pub fn label(name: String, span: Span) -> Line {
        Line { what: What::Label, word: "", operands: name, span, reads: 0, writes: 0, single: true }
    }

    fn nop(span: Span) -> Line {
        let operands = String::new();
        Line { what: What::Plain, word: "nop", operands, span, reads: 0, writes: 0, single: true }
    }

    fn is_nop(&self) -> bool {
        self.word == "nop"
    }

    fn touches_memory(&self) -> bool {
        matches!(self.what, What::Load | What::Store)
    }

    /// Starts a multiplication or a division, or writes `HI` or `LO`.
    fn starts_product(&self) -> bool {
        self.writes & PRODUCT != 0 && !matches!(self.what, What::Asm { .. } | What::Jump)
    }

    /// True if it may go somewhere else.
    fn moves(&self) -> bool {
        matches!(self.what, What::Plain | What::Store)
            && self.single
            && !self.is_nop()
            && (self.reads | self.writes) & PRODUCT == 0
    }

    fn same_line(&self, other: &Line) -> bool {
        (self.span.file, self.span.line) == (other.span.file, other.span.line)
    }

    /// True if two lines give the same in either order.
    fn swaps(&self, other: &Line) -> bool {
        self.writes & (other.reads | other.writes) == 0
            && self.reads & other.writes == 0
            && !(self.touches_memory() && other.touches_memory())
    }

    /// True if it can't come right after `load`.
    fn waits_for(&self, load: &Line) -> bool {
        match (&load.what, &self.what) {
            (What::Load, What::Asm { .. }) => true,
            (What::Load, _) => self.reads & load.writes != 0,
            _ => false,
        }
    }
}

pub fn fill(lines: &mut Vec<Line>) {
    loads(lines);
    jumps(lines);
    products(lines);
}

/// True if taking out the line at `i` leaves a load right before what reads its register.
fn separates(lines: &[Line], i: usize) -> bool {
    let before = lines[..i].iter().rfind(|l| l.what != What::Label);
    before.is_some_and(|load| next(lines, i).is_some_and(|n| n.waits_for(load)))
}

/// The instruction that comes next in memory, past the labels.
fn next(lines: &[Line], i: usize) -> Option<&Line> {
    lines[i + 1..].iter().find(|l| l.what != What::Label)
}

fn loads(lines: &mut Vec<Line>) {
    let mut i = 0;
    while i < lines.len() {
        if matches!(lines[i].what, What::Asm { ends: Ends::Load, .. }) {
            let span = lines[i].span;
            lines.insert(i + 1, Line::nop(span));
        }
        if lines[i].what != What::Load || !next(lines, i).is_some_and(|n| n.waits_for(&lines[i])) {
            i += 1;
            continue;
        }
        if let Some(j) = later(lines, i) {
            let moved = lines.remove(j);
            lines.insert(i + 1, moved);
        } else if let Some(j) = earlier(lines, i) {
            let moved = lines.remove(j);
            lines.insert(i, moved);
        } else {
            let span = lines[i].span;
            lines.insert(i + 1, Line::nop(span));
        }
        i += 1;
    }
    // what had to wait may have gone to fill another place
    let mut i = 1;
    while i < lines.len() {
        let waited = lines[i].is_nop() && lines[i - 1].what == What::Load;
        if waited && !next(lines, i).is_some_and(|n| n.waits_for(&lines[i - 1])) {
            lines.remove(i);
        } else {
            i += 1;
        }
    }
}

/// An instruction after the load at `i` that can come right after it.
fn later(lines: &[Line], i: usize) -> Option<usize> {
    for j in i + 1..lines.len() {
        let l = &lines[j];
        if matches!(l.what, What::Jump | What::Label | What::Asm { .. }) || !l.same_line(&lines[i]) {
            return None;
        }
        if j > i + 1 && l.moves() && l.swaps(&lines[i]) && lines[i + 1..j].iter().all(|x| l.swaps(x)) {
            return Some(j);
        }
    }
    None
}

/// An instruction before the line at `i` that can come right after it.
fn earlier(lines: &[Line], i: usize) -> Option<usize> {
    for j in (0..i).rev() {
        let l = &lines[j];
        if matches!(l.what, What::Jump | What::Label | What::Asm { .. }) || !l.same_line(&lines[i]) {
            return None;
        }
        // what is in a jump's slot belongs to it
        if j > 0 && lines[j - 1].what == What::Jump {
            return None;
        }
        if l.moves() && lines[j + 1..=i].iter().all(|x| l.swaps(x)) && !separates(lines, j) {
            return Some(j);
        }
    }
    None
}

fn jumps(lines: &mut Vec<Line>) {
    let mut i = 0;
    while i < lines.len() {
        if lines[i].what == What::Jump {
            // the frame is given back there, whatever the line
            if lines.get(i + 1).is_some_and(|l| l.word == "rfe") {
                i += 1;
                continue;
            }
            match earlier(lines, i) {
                Some(j) => {
                    let moved = lines.remove(j);
                    lines.insert(i, moved);
                }
                None => {
                    let span = lines[i].span;
                    lines.insert(i + 1, Line::nop(span));
                    i += 1;
                }
            }
        }
        i += 1;
    }
}

/// Keeps two instructions between reading `HI` or `LO` and the next product: the CPU may mix them up.
fn products(lines: &mut Vec<Line>) {
    let mut i = 0;
    while i < lines.len() {
        let reads = match &lines[i].what {
            What::Asm { ends, .. } => *ends == Ends::Product,
            _ => lines[i].reads & PRODUCT != 0,
        };
        if reads {
            let mut at = i + 1;
            let mut between = 0;
            while between < 2 {
                match lines.get(at) {
                    Some(l) if l.what == What::Label => {}
                    Some(l) if l.starts_product() || matches!(l.what, What::Asm { .. }) => {
                        let span = lines[i].span;
                        (between..2).for_each(|_| lines.insert(at, Line::nop(span)));
                        break;
                    }
                    Some(_) => between += 1,
                    None => break,
                }
                at += 1;
            }
        }
        i += 1;
    }
}

/// What a jump that keeps going writes: the return address.
pub const LINK: u64 = 1 << RA.0;

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines as `word dst a b`, with a number for the source line before them.
    fn run(source: &str) -> String {
        let mut lines = Vec::new();
        for (n, text) in source.split(';').map(str::trim).enumerate() {
            let mut words: Vec<&str> = text.split(' ').collect();
            let line = words[0].parse().map(|n: u32| (words.remove(0), n).1).unwrap_or(1);
            let span = Span { file: 0, line, col: n as u32, len: 1 };
            let bits = |names: &[&str]| names.iter().fold(0, |s, r| s | Reg::parse(r).bit());
            let (what, reads, writes) = match words[0] {
                "lw" => (What::Load, bits(&words[2..]), bits(&words[1..2])),
                "sw" => (What::Store, bits(&words[1..]), 0),
                "beq" => (What::Jump, bits(&words[1..]), 0),
                "jal" => (What::Jump, 0, LINK),
                "mult" => (What::Plain, bits(&words[1..]), bits(&["hi", "lo"])),
                "mflo" => (What::Plain, bits(&["lo"]), bits(&words[1..])),
                "label" => (What::Label, 0, 0),
                _ => (What::Plain, bits(&words[2..]), bits(&words[1..2])),
            };
            let word: &'static str = ["lw", "sw", "beq", "jal", "mult", "mflo", "label", "add", "la"]
                .into_iter()
                .find(|w| *w == words[0])
                .unwrap();
            let operands = words[1..].join(" ");
            lines.push(Line { what, word, operands, span, reads, writes, single: word != "la" });
        }
        fill(&mut lines);
        let text = lines.iter().map(|l| format!("{} {}", l.word, l.operands).trim().to_string());
        text.collect::<Vec<_>>().join("; ")
    }

    #[test]
    fn loads_wait() {
        assert_eq!(run("lw t0 a0; add t1 t0"), "lw t0 a0; nop; add t1 t0");
        assert_eq!(run("lw t0 a0; add t1 t2"), "lw t0 a0; add t1 t2");
        // a later instruction, or an earlier one, of the line
        assert_eq!(run("lw t0 a0; add t1 t0; add t2 a1"), "lw t0 a0; add t2 a1; add t1 t0");
        assert_eq!(run("lw t0 a0; add t1 t0; 2 add t2 a1"), "lw t0 a0; nop; add t1 t0; add t2 a1");
        assert_eq!(run("add t2 a1; lw t0 a0; add t1 t0"), "lw t0 a0; add t2 a1; add t1 t0");
        assert_eq!(run("add a0 a1; lw t0 a0; add t1 t0"), "add a0 a1; lw t0 a0; nop; add t1 t0");
        // accesses keep their order
        assert_eq!(run("sw a1 a2; lw t0 a0; add t1 t0"), "sw a1 a2; lw t0 a0; nop; add t1 t0");
        // the two things an instruction is between may not meet
        assert_eq!(
            run("lw t3 a0; add t2 a1; add t4 t3; lw t0 a0; add t1 t0"),
            "lw t3 a0; add t2 a1; lw t0 a0; add t4 t3; add t1 t0"
        );
        assert_eq!(run("lw t0 a0; label; add t1 t0"), "lw t0 a0; nop; label; add t1 t0");
        assert_eq!(
            run("lw t0 a0; label; add t3 a1; add t1 t0; lw t2 a0; add t4 t2"),
            "lw t0 a0; label; add t3 a1; lw t2 a0; add t1 t0; add t4 t2"
        );
        // the first `add` waits for its load, and then goes where the second one is waited for
        assert_eq!(run("lw t0 a0; add t0 t0; lw t1 a0; add t2 t0 t1"), "lw t0 a0; lw t1 a0; add t0 t0; add t2 t0 t1");
    }

    #[test]
    fn jumps_run_one_more() {
        assert_eq!(run("add t1 t2; beq t0 t3"), "beq t0 t3; add t1 t2");
        assert_eq!(run("add t0 t2; beq t0 t3"), "add t0 t2; beq t0 t3; nop");
        assert_eq!(run("la t1; beq t0 t3"), "la t1; beq t0 t3; nop");
        assert_eq!(run("add t1 t2; 2 beq t0 t3"), "add t1 t2; beq t0 t3; nop");
        assert_eq!(run("sw t1 t2; jal; add t3 t4"), "jal; sw t1 t2; add t3 t4");
        assert_eq!(run("lw t1 t2; beq t0 t3"), "lw t1 t2; beq t0 t3; nop");
        assert_eq!(run("add ra t2; jal"), "add ra t2; jal; nop");
        assert_eq!(run("beq t0 t3; beq t0 t4"), "beq t0 t3; nop; beq t0 t4; nop");
        assert_eq!(run("lw t0 a0; beq t0 t3"), "lw t0 a0; nop; beq t0 t3; nop");
        // one instruction can't do for both
        assert_eq!(run("add t1 t2; beq t0 t3; beq t0 t4"), "beq t0 t3; add t1 t2; beq t0 t4; nop");
    }

    #[test]
    fn products_wait() {
        assert_eq!(run("mult t0 t1; mflo t2; mult t2 t3"), "mult t0 t1; mflo t2; nop; nop; mult t2 t3");
        assert_eq!(run("mflo t2; add t3 t4; label; mult t2 t3"), "mflo t2; add t3 t4; label; nop; mult t2 t3");
        assert_eq!(run("mflo t2; jal; mult t2 t3"), "mflo t2; jal; nop; mult t2 t3");
    }
}
