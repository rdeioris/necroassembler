//! Multiplying, dividing, shifting by a number only known later, and copying. All but those of 32 bits work
//! on registers alone, so that a handler can use the same ones.

/// One of the compiler's own routines, by the bytes of what it works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Routine {
    /// A = H * L
    Multiply8,
    /// HL = BC * DE
    Multiply16,
    /// HL and BC, its low half, = BC * DE
    MultiplyWide,
    MultiplyWideSigned,
    /// H = H / L, A = H % L
    DivideU8,
    DivideI8,
    /// HL = HL / DE, DE = HL % DE
    DivideU16,
    DivideI16,
    /// A and HL by A places
    Left8,
    Right8,
    RightSigned8,
    Left16,
    Right16,
    RightSigned16,
    /// BC bytes from HL to DE, with one more in B unless C is 0
    Copy,
    /// On `math_a`, `math_b` and `math_rest`
    Multiply32,
    DivideU32,
    DivideI32,
    Left32,
    Right32,
    RightSigned32,
}

use Routine::*;

impl Routine {
    /// Which of B, C, D and E it changes, as a mask.
    pub fn changes(self) -> u16 {
        match self {
            Multiply8 | Left8 | Right8 | RightSigned8 | Left16 | Right16 | RightSigned16 => 0,
            Left32 | Right32 | RightSigned32 => 0,
            DivideU8 | DivideI8 | Multiply16 | MultiplyWide => 0b0011,
            _ => 0b1111,
        }
    }

    /// The routine it runs itself.
    pub fn inner(self) -> Option<Routine> {
        match self {
            MultiplyWideSigned => Some(MultiplyWide),
            DivideI8 => Some(DivideU8),
            DivideI16 => Some(DivideU16),
            DivideI32 => Some(DivideU32),
            _ => None,
        }
    }

    /// True if it works on memory, of which each level of interrupt has its own.
    pub fn in_memory(self) -> bool {
        matches!(self, Multiply32 | DivideU32 | DivideI32 | Left32 | Right32 | RightSigned32)
    }

    /// The bytes it leaves on the stack at most, its own return aside.
    pub fn stack(self) -> u32 {
        match self {
            DivideU16 => 2,
            MultiplyWideSigned | DivideI8 | DivideI32 => 4,
            DivideI16 => 8,
            _ => 0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Multiply8 => "multiply_8",
            Multiply16 => "multiply_16",
            MultiplyWide => "multiply_u16_u32",
            MultiplyWideSigned => "multiply_i16_i32",
            DivideU8 => "divide_u8",
            DivideI8 => "divide_i8",
            DivideU16 => "divide_u16",
            DivideI16 => "divide_i16",
            Left8 => "shift_left_8",
            Right8 => "shift_right_u8",
            RightSigned8 => "shift_right_i8",
            Left16 => "shift_left_16",
            Right16 => "shift_right_u16",
            RightSigned16 => "shift_right_i16",
            Copy => "copy_bytes",
            Multiply32 => "multiply_32",
            DivideU32 => "divide_u32",
            DivideI32 => "divide_i32",
            Left32 => "shift_left_32",
            Right32 => "shift_right_u32",
            RightSigned32 => "shift_right_i32",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Multiply8 => "A = H * L",
            Multiply16 => "HL = BC * DE",
            MultiplyWide => "HL and then BC = BC * DE, without signs",
            MultiplyWideSigned => "HL and then BC = BC * DE, with signs",
            DivideU8 => "A = H % L, and then H = H / L, without signs",
            DivideI8 => "A = H % L, and then H = H / L, with signs",
            DivideU16 => "DE = HL % DE, and then HL = HL / DE, without signs",
            DivideI16 => "DE = HL % DE, and then HL = HL / DE, with signs",
            Left8 => "A = A << H",
            Right8 => "A = A >> H, without a sign",
            RightSigned8 => "A = A >> H, with its sign",
            Left16 => "HL = HL << A",
            Right16 => "HL = HL >> A, without a sign",
            RightSigned16 => "HL = HL >> A, with its sign",
            Copy => "copies from HL to DE: C bytes, and 256 for each of B after the first",
            Multiply32 => "rest = a * b",
            DivideU32 => "a = a / b and rest = a % b, without signs",
            DivideI32 => "a = a / b and rest = a % b, with signs",
            Left32 => "a = a << A",
            Right32 => "a = a >> A, without a sign",
            RightSigned32 => "a = a >> A, with its sign",
        }
    }
}

/// What each part of the memory for these is called.
pub const PARTS: [&str; 4] = ["math_a", "math_b", "math_rest", "math_sign"];

/// The lines of a routine: labels end in a colon, and `A+0` and so on in parentheses, or after `HL,`, stand
/// for its memory. `UNSIGNED` is the routine without signs.
pub fn body(r: Routine) -> Vec<String> {
    let text = match r {
        Multiply8 => "XOR A|JR .test|.add:|ADD A,L|.next:|SLA L|.test:|SRL H|JR C,.add|JR NZ,.next|RET",
        Multiply16 => {
            // a small number is the quicker in BC
            "LD HL,0|LD A,B|OR A|JR Z,.low|LD A,16|.bit:|ADD HL,HL|RL C|RL B|JR NC,.next|ADD HL,DE|.next:|\
             DEC A|JR NZ,.bit|RET|.low:|LD A,8|.bits:|ADD HL,HL|RL C|JR NC,.on|ADD HL,DE|.on:|DEC A|\
             JR NZ,.bits|RET"
        }
        MultiplyWide => {
            "LD HL,0|LD A,16|SRL B|RR C|.bit:|JR NC,.next|ADD HL,DE|.next:|RR H|RR L|RR B|RR C|DEC A|\
             JR NZ,.bit|RET"
        }
        MultiplyWideSigned => {
            // a side below 0 was taken for 65536 more: that many of the other have to go
            "LD HL,0|BIT 7,D|JR Z,.one|ADD HL,BC|.one:|BIT 7,B|JR Z,.two|ADD HL,DE|.two:|PUSH HL|CALL UNSIGNED|\
             POP DE|LD A,L|SUB E|LD L,A|LD A,H|SBC A,D|LD H,A|RET"
        }
        DivideU8 => {
            "XOR A|LD B,8|.bit:|SLA H|RLA|JR C,.take|CP L|JR C,.next|.take:|SUB L|INC H|.next:|DEC B|\
             JR NZ,.bit|RET"
        }
        DivideI8 => {
            "LD A,H|LD C,A|XOR L|PUSH AF|BIT 7,L|JR Z,.one|XOR A|SUB L|LD L,A|.one:|BIT 7,H|JR Z,.two|XOR A|\
             SUB H|LD H,A|.two:|CALL UNSIGNED|BIT 7,C|JR Z,.three|CPL|INC A|.three:|LD C,A|POP AF|ADD A,A|\
             JR NC,.four|XOR A|SUB H|LD H,A|.four:|LD A,C|RET"
        }
        DivideU16 => {
            // dividing by less than 256 needs 8 bits of rest, which A holds
            "LD A,D|OR A|JR NZ,.wide|LD B,16|LD C,E|.bit:|ADD HL,HL|RLA|JR C,.take|CP C|JR C,.next|.take:|\
             SUB C|INC L|.next:|DEC B|JR NZ,.bit|LD D,B|LD E,A|RET|.wide:|LD B,H|LD C,L|LD HL,0|LD A,16|\
             .bits:|PUSH AF|SLA C|RL B|RL L|RL H|JR C,.less|LD A,L|SUB E|LD A,H|SBC A,D|JR C,.on|.less:|LD A,L|\
             SUB E|LD L,A|LD A,H|SBC A,D|LD H,A|INC C|.on:|POP AF|DEC A|JR NZ,.bits|LD D,H|LD E,L|LD H,B|LD L,C|RET"
        }
        DivideI16 => {
            "LD A,H|PUSH AF|XOR D|PUSH AF|BIT 7,D|JR Z,.one|XOR A|SUB E|LD E,A|SBC A,A|SUB D|LD D,A|.one:|\
             BIT 7,H|JR Z,.two|XOR A|SUB L|LD L,A|SBC A,A|SUB H|LD H,A|.two:|CALL UNSIGNED|POP AF|ADD A,A|\
             JR NC,.three|XOR A|SUB L|LD L,A|SBC A,A|SUB H|LD H,A|.three:|POP AF|ADD A,A|RET NC|XOR A|SUB E|\
             LD E,A|SBC A,A|SUB D|LD D,A|RET"
        }
        Left8 | Right8 | RightSigned8 => match r {
            Left8 => "INC H|JR .test|.place:|ADD A,A|.test:|DEC H|JR NZ,.place|RET",
            Right8 => "INC H|JR .test|.place:|SRL A|.test:|DEC H|JR NZ,.place|RET",
            _ => "INC H|JR .test|.place:|SRA A|.test:|DEC H|JR NZ,.place|RET",
        },
        Left16 => "INC A|JR .test|.place:|ADD HL,HL|.test:|DEC A|JR NZ,.place|RET",
        Right16 => "INC A|JR .test|.place:|SRL H|RR L|.test:|DEC A|JR NZ,.place|RET",
        RightSigned16 => "INC A|JR .test|.place:|SRA H|RR L|.test:|DEC A|JR NZ,.place|RET",
        Copy => ".byte:|LD A,(HL+)|LD (DE),A|INC DE|DEC C|JR NZ,.byte|DEC B|JR NZ,.byte|RET",
        Left32 => {
            "INC A|JR .test|.place:|LD HL,A+0|SLA (HL)|INC HL|RL (HL)|INC HL|RL (HL)|INC HL|RL (HL)|.test:|\
             DEC A|JR NZ,.place|RET"
        }
        Right32 | RightSigned32 => {
            let first = if r == Right32 { "SRL (HL)" } else { "SRA (HL)" };
            let text = format!(
                "INC A|JR .test|.place:|LD HL,A+3|{first}|DEC HL|RR (HL)|DEC HL|RR (HL)|DEC HL|RR (HL)|.test:|\
                 DEC A|JR NZ,.place|RET"
            );
            return lines(&[&text]);
        }
        Multiply32 => {
            return lines(&[
                "XOR A|LD (REST+0),A|LD (REST+1),A|LD (REST+2),A|LD (REST+3),A|LD B,32|.bit:",
                "LD HL,A+3|SRL (HL)|DEC HL|RR (HL)|DEC HL|RR (HL)|DEC HL|RR (HL)|JR NC,.next",
                "LD HL,B+0|LD DE,REST+0|LD C,4|XOR A|.sum:|LD A,(DE)|ADC A,(HL)|LD (DE),A|INC HL|INC DE|DEC C|\
                 JR NZ,.sum",
                ".next:|LD HL,B+0|SLA (HL)|INC HL|RL (HL)|INC HL|RL (HL)|INC HL|RL (HL)|DEC B|JR NZ,.bit|RET",
            ])
        }
        DivideU32 => {
            return lines(&[
                "XOR A|LD (REST+0),A|LD (REST+1),A|LD (REST+2),A|LD (REST+3),A|LD B,32|.bit:",
                "LD HL,A+0|SLA (HL)|INC HL|RL (HL)|INC HL|RL (HL)|INC HL|RL (HL)",
                "LD HL,REST+0|RL (HL)|INC HL|RL (HL)|INC HL|RL (HL)|INC HL|RL (HL)|JR C,.take",
                "LD DE,REST+0|LD HL,B+0|LD C,4|XOR A|.compare:|LD A,(DE)|SBC A,(HL)|INC HL|INC DE|DEC C|\
                 JR NZ,.compare|JR C,.next",
                ".take:|LD DE,REST+0|LD HL,B+0|LD C,4|XOR A|.less:|LD A,(DE)|SBC A,(HL)|LD (DE),A|INC HL|INC DE|\
                 DEC C|JR NZ,.less|LD HL,A+0|INC (HL)",
                ".next:|DEC B|JR NZ,.bit|RET",
            ])
        }
        DivideI32 => {
            let negate = |what: &str| {
                format!(
                    "XOR A|LD HL,{what}+0|SUB (HL)|LD (HL+),A|LD A,0|SBC A,(HL)|LD (HL+),A|LD A,0|SBC A,(HL)|\
                     LD (HL+),A|LD A,0|SBC A,(HL)|LD (HL),A"
                )
            };
            let (a, b, rest) = (negate("A"), negate("B"), negate("REST"));
            return lines(&[
                "LD A,(B+3)|LD B,A|LD A,(A+3)|LD C,A|XOR B|LD B,A|PUSH BC|XOR C|ADD A,A|JR NC,.one",
                &b,
                ".one:|LD A,(A+3)|ADD A,A|JR NC,.two",
                &a,
                ".two:|CALL UNSIGNED|POP BC|PUSH BC|BIT 7,B|JR Z,.three",
                &a,
                ".three:|POP BC|BIT 7,C|RET Z",
                &rest,
                "RET",
            ]);
        }
    };
    lines(&[text])
}

fn lines(parts: &[&str]) -> Vec<String> {
    parts.iter().flat_map(|p| p.split('|')).map(|l| l.trim().to_string()).collect()
}
