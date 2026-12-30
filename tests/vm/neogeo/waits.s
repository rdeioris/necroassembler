; The same 32 instructions run from each kind of memory; the Rust test times them from one label to the next
; and compares the figures with the table of timing.rs.

                include "test.inc"

body            macro
                rept    32
                nop
                endr
                endm

test            lea     ram_code,a0
                lea     $101000,a1
                moveq   #40-1,d0
.copy           move.w  (a0)+,(a1)+
                dbra    d0,.copy
                move.w  #0,$200000

p1_from         body
p1_to           nop
                jsr     bank_code
                jsr     $101000
card_from       nop
                tst.w   MEMCARD
card_to         nop
data_from       nop
                tst.w   $100000
data_to         nop
                bra.w   pass

ram_code        .logical $101000
ram_from        body
ram_to          nop
                rts
                .endlogical

                .prom 1
bank_code
p2_from         body
p2_to           nop
                rts
