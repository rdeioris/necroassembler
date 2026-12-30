//! What the 68000 has no instruction for: 32-bit multiplication and division. Each routine takes `d0`
//! and `d1`, and leaves every other register as it was.

use super::ins::Runtime;

pub const ALL: [Runtime; 3] = [Runtime::Multiply, Runtime::DivideSigned, Runtime::DivideUnsigned];

pub fn name(r: Runtime) -> &'static str {
    match r {
        Runtime::Multiply => "multiply",
        Runtime::DivideUnsigned => "divide_unsigned",
        Runtime::DivideSigned => "divide_signed",
    }
}

pub fn title(r: Runtime) -> &'static str {
    match r {
        Runtime::Multiply => "d0 = d0 * d1, 32 bits",
        Runtime::DivideUnsigned => "d0 = d0 / d1, with the remainder in d1, 32 bits unsigned",
        Runtime::DivideSigned => {
            "d0 = d0 / d1, with the remainder in d1, 32 bits signed: the quotient goes towards zero"
        }
    }
}

/// The body, where `UNSIGNED` stands for the name of that routine.
pub fn body(r: Runtime) -> &'static str {
    match r {
        Runtime::Multiply => MULTIPLY,
        Runtime::DivideUnsigned => DIVIDE_UNSIGNED,
        Runtime::DivideSigned => DIVIDE_SIGNED,
    }
}

const MULTIPLY: &str = "
        movem.l d2-d3,-(sp)
        move.l  d0,d2
        swap    d2
        mulu.w  d1,d2           ; high by low
        move.l  d1,d3
        swap    d3
        mulu.w  d0,d3           ; low by high
        add.w   d3,d2
        swap    d2
        clr.w   d2
        mulu.w  d1,d0           ; low by low
        add.l   d2,d0
        movem.l (sp)+,d2-d3
        rts
";

const DIVIDE_UNSIGNED: &str = "
        movem.l d2-d3,-(sp)
        move.l  d0,d2
        clr.w   d2
        swap    d2              ; the high word of the number
        swap    d1
        tst.w   d1
        bne.s   .long
        swap    d1              ; by a word: two divisions of the CPU
        divu.w  d1,d2
        move.w  d2,d3
        move.w  d0,d2
        divu.w  d1,d2
        move.w  d3,d0
        swap    d0
        move.w  d2,d0
        clr.w   d2
        swap    d2
        bra.s   .done
.long:  swap    d1              ; by more: the quotient has 16 bits, found one by one
        swap    d0
        clr.w   d0
        moveq   #16-1,d3
.bit:   add.l   d0,d0
        addx.l  d2,d2
        cmp.l   d1,d2
        bcs.s   .next
        sub.l   d1,d2
        addq.w  #1,d0
.next:  dbf     d3,.bit
.done:  move.l  d2,d1
        movem.l (sp)+,d2-d3
        rts
";

const DIVIDE_SIGNED: &str = "
        movem.l d2-d3,-(sp)
        move.l  d0,d2           ; the sign of the remainder
        move.l  d0,d3
        eor.l   d1,d3           ; the sign of the quotient
        tst.l   d0
        bpl.s   .first
        neg.l   d0
.first: tst.l   d1
        bpl.s   .second
        neg.l   d1
.second:
        jsr     UNSIGNED
        tst.l   d3
        bpl.s   .third
        neg.l   d0
.third: tst.l   d2
        bpl.s   .done
        neg.l   d1
.done:  movem.l (sp)+,d2-d3
        rts
";
