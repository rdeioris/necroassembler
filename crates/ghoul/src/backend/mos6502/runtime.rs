//! Multiplying and dividing, which the CPU can't do. They work on `math_a` and `math_b`.

use super::ins::Routine;

pub fn name(r: Routine) -> String {
    match r {
        Routine::Multiply(n) => format!("multiply_{}", 8 * n),
        Routine::DivideUnsigned(n) => format!("divide_u{}", 8 * n),
        Routine::DivideSigned(n) => format!("divide_i{}", 8 * n),
    }
}

pub fn title(r: Routine) -> &'static str {
    match r {
        Routine::Multiply(1) => "A = a * b",
        Routine::Multiply(_) => "rest = a * b",
        Routine::DivideUnsigned(_) => "a = a / b and rest = a % b, without signs",
        Routine::DivideSigned(_) => "a = a / b and rest = a % b, with signs",
    }
}

/// What each part of the memory for these is called.
pub const PARTS: [&str; 4] = ["math_a", "math_b", "math_rest", "math_sign"];

/// The lines of a routine: labels end in a colon, and `A`, `B`, `REST` and `SIGN` stand for its memory.
/// `UNSIGNED` is the routine without signs.
pub fn body(r: Routine) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut put = |s: &str| out.push(s.to_string());
    // one instruction for each byte, from the lowest or the highest
    let up = |n: u32, first: &str, next: &str, on: &str| -> Vec<String> {
        (0..n).map(|k| format!("{} {on}+{k}", if k == 0 { first } else { next })).collect()
    };
    match r {
        Routine::Multiply(1) => {
            for l in ["LDA #0", "BEQ .test", ".add:", "CLC", "ADC B+0", ".next:", "ASL B+0", ".test:", "LSR A+0"] {
                put(l);
            }
            for l in ["BCS .add", "BNE .next", "RTS"] {
                put(l);
            }
        }
        Routine::Multiply(n) => {
            put("LDA #0");
            (0..n).for_each(|k| put(&format!("STA REST+{k}")));
            put("BEQ .test");
            put(".add:");
            put("CLC");
            for k in 0..n {
                put(&format!("LDA REST+{k}"));
                put(&format!("ADC B+{k}"));
                put(&format!("STA REST+{k}"));
            }
            put(".next:");
            up(n, "ASL", "ROL", "B").iter().for_each(|l| put(l));
            put(".test:");
            for k in (0..n).rev() {
                put(&format!("{} A+{k}", if k + 1 == n { "LSR" } else { "ROR" }));
            }
            put("BCS .add");
            put("LDA A+0");
            (1..n).for_each(|k| put(&format!("ORA A+{k}")));
            put("BNE .next");
            put("RTS");
        }
        Routine::DivideUnsigned(1) => {
            for l in ["LDA #0", "LDX #8", ".bit:", "ASL A+0", "ROL", "BCS .take", "CMP B+0", "BCC .skip", ".take:"] {
                put(l);
            }
            for l in ["SBC B+0", "INC A+0", ".skip:", "DEX", "BNE .bit", "STA REST+0", "RTS"] {
                put(l);
            }
        }
        Routine::DivideUnsigned(n) => {
            put("LDA #0");
            (0..n).for_each(|k| put(&format!("STA REST+{k}")));
            put(&format!("LDX #{}", 8 * n));
            put(".bit:");
            up(n, "ASL", "ROL", "A").iter().for_each(|l| put(l));
            up(n, "ROL", "ROL", "REST").iter().for_each(|l| put(l));
            put("BCS .take");
            for k in 0..n {
                put(&format!("LDA REST+{k}"));
                put(&format!("{} B+{k}", if k == 0 { "CMP" } else { "SBC" }));
            }
            put("BCC .skip");
            put(".take:");
            for k in 0..n {
                put(&format!("LDA REST+{k}"));
                put(&format!("SBC B+{k}"));
                put(&format!("STA REST+{k}"));
            }
            for l in ["INC A+0", ".skip:", "DEX", "BNE .bit", "RTS"] {
                put(l);
            }
        }
        Routine::DivideSigned(n) => {
            let h = n - 1;
            let negate = |what: &str, label: &str, put: &mut dyn FnMut(&str)| {
                put(&format!("BPL {label}"));
                put("SEC");
                for k in 0..n {
                    put("LDA #0");
                    put(&format!("SBC {what}+{k}"));
                    put(&format!("STA {what}+{k}"));
                }
                put(&format!("{label}:"));
            };
            put(&format!("LDA A+{h}"));
            put("STA SIGN+1");
            put(&format!("EOR B+{h}"));
            put("STA SIGN+0");
            put(&format!("LDA B+{h}"));
            negate("B", ".one", &mut put);
            put(&format!("LDA A+{h}"));
            negate("A", ".two", &mut put);
            put("JSR UNSIGNED");
            put("LDA SIGN+0");
            negate("A", ".three", &mut put);
            put("LDA SIGN+1");
            negate("REST", ".four", &mut put);
            put("RTS");
        }
    }
    out
}
