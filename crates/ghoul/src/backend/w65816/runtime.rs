//! Multiplying and dividing, which the CPU can't do. They work on `math_a` and `math_b`, 16 bits at a time.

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
        Routine::Multiply(2) => "A = a * b",
        Routine::Multiply(_) => "rest = a * b",
        Routine::DivideUnsigned(_) => "a = a / b and rest = a % b, without signs",
        Routine::DivideSigned(_) => "a = a / b and rest = a % b, with signs",
    }
}

/// What each part of the memory for these is called.
pub const PARTS: [&str; 4] = ["math_a", "math_b", "math_rest", "math_sign"];

/// The lines of a routine: labels end in a colon, and `A`, `B`, `REST` and `SIGN` stand for its memory.
/// `UNSIGNED` is the routine without signs.
pub fn body(r: Routine) -> String {
    match r {
        Routine::Multiply(2) => {
            "LDA #0;BRA .test;.add:;CLC;ADC B+0;.next:;ASL B+0;.test:;LSR A+0;BCS .add;BNE .next;RTS".into()
        }
        Routine::Multiply(_) => "STZ REST+0;STZ REST+2;BRA .test;\
            .add:;CLC;LDA REST+0;ADC B+0;STA REST+0;LDA REST+2;ADC B+2;STA REST+2;\
            .next:;ASL B+0;ROL B+2;\
            .test:;LSR A+2;ROR A+0;BCS .add;BNE .next;LDA A+2;BNE .next;RTS"
            .into(),
        Routine::DivideUnsigned(2) => "LDA #0;LDX #16;.bit:;ASL A+0;ROL;BCS .take;CMP B+0;BCC .skip;\
            .take:;SBC B+0;INC A+0;.skip:;DEX;BNE .bit;STA REST+0;RTS"
            .into(),
        Routine::DivideUnsigned(_) => "STZ REST+0;STZ REST+2;LDX #32;\
            .bit:;ASL A+0;ROL A+2;ROL REST+0;ROL REST+2;BCS .take;\
            LDA REST+0;CMP B+0;LDA REST+2;SBC B+2;BCC .skip;\
            .take:;LDA REST+0;SBC B+0;STA REST+0;LDA REST+2;SBC B+2;STA REST+2;INC A+0;\
            .skip:;DEX;BNE .bit;RTS"
            .into(),
        Routine::DivideSigned(n) => {
            let h = n - 2;
            let negate = |what: &str, label: &str| {
                let parts = (0..n / 2).map(|k| format!("LDA #0;SBC {what}+{0};STA {what}+{0};", 2 * k));
                format!("BPL {label};SEC;{}{label}:;", parts.collect::<String>())
            };
            format!(
                "LDA A+{h};STA SIGN+2;EOR B+{h};STA SIGN+0;LDA B+{h};{}LDA A+{h};{}JSR UNSIGNED;\
                 LDA SIGN+0;{}LDA SIGN+2;{}RTS",
                negate("B", ".one"),
                negate("A", ".two"),
                negate("A", ".three"),
                negate("REST", ".four")
            )
        }
    }
}
