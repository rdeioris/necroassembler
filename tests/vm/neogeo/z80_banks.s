; The Z80's memory: the four windows and their banks, the RAM, the ROM that takes no writes.

                .include "test.inc"
                .include "sound.inc"

test            bsr.w   z80_ready
                lea     .answers(pc),a3
                move.w  #$10,d5
.next           move.b  d5,d0
                bsr.w   command
                moveq   #0,d4
.byte           cmp.b   #$FF,(a3)
                beq.s   .end
                move.w  d4,d0
                bsr.w   result
                move.b  (a3)+,d6
                expect_b d6,d0
                addq.w  #1,d4
                bra.s   .byte
.end            addq.l  #1,a3
                addq.w  #1,d5
                cmp.w   #$13,d5
                bne.s   .next
                bra.w   pass

.answers        dc.b    16,23,24,27,28,29,30,30,$FF
                dc.b    7*8,7*8+7,9*4,9*4+3,20*2,20*2+1,25,25,$FF
                dc.b    $A5,7*8,$FF
                even

                .mrom
                .z80    "z80_banks_sound.s"
                .org    $8000
page            set     16
                rept    112
                dcb.b   $800,page
page            set     page+1
                endr
