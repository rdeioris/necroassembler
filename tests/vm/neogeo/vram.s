; VRAM through its registers: the address, the modulo and its limits, the read buffer, the fast part's
; mirrors and the registers' own. Every access keeps SNK's distances.

                include "test.inc"

DATA            equ     REG_VRAMRW

at              macro                           ; a new address, and time for the first read
                move.w  \1,REG_VRAMADDR
                nop
                nop
                nop
                nop
                endm

test            move.w  #1,REG_VRAMMOD          ; written in order
                expect_w #1,REG_VRAMMOD
                move.w  #$1000,REG_VRAMADDR
                move.w  #$1111,DATA
                nop
                nop
                move.w  #$2222,DATA
                nop
                nop
                move.w  #$3333,DATA
                nop
                nop
                nop
                nop
                at      #$1000
                expect_w #$1111,DATA
                expect_w #$1111,DATA            ; a read doesn't move the address
                at      #$1001
                expect_w #$2222,DATA
                expect_w #$2222,REG_VRAMADDR    ; the address reads as the data
                at      #$1002
                expect_w #$3333,DATA

                move.w  #$20,REG_VRAMMOD        ; by columns, and backwards
                at      #$7000
                move.w  #$4444,DATA
                nop
                nop
                move.w  #$5555,DATA
                nop
                nop
                nop
                nop
                at      #$7020
                expect_w #$5555,DATA
                move.w  #-1,REG_VRAMMOD
                move.w  #$6666,DATA
                nop
                nop
                move.w  #$7777,DATA
                nop
                nop
                nop
                nop
                at      #$701F
                expect_w #$7777,DATA

                move.w  #1,REG_VRAMMOD          ; the modulo stays in its half of VRAM
                at      #$FFFF
                move.w  #$8888,DATA             ; $FFFF is the fast part's last word, $87FF
                nop
                nop
                move.w  #$9999,DATA             ; and the next its first
                nop
                nop
                nop
                nop
                at      #$87FF
                expect_w #$8888,DATA
                at      #$8000
                expect_w #$9999,DATA
                at      #$F800
                expect_w #$9999,DATA
                at      #$7FFF
                move.w  #$AAAA,DATA
                nop
                nop
                move.w  #$BBBB,DATA
                nop
                nop
                nop
                nop
                at      #$0000
                expect_w #$BBBB,DATA

                move.b  #$5A,DATA               ; an even byte is written twice, an odd one nowhere
                nop
                nop
                nop
                nop
                at      #$0000
                expect_w #$5A5A,DATA
                move.b  #$77,DATA+1
                nop
                nop
                nop
                nop
                at      #$0000
                expect_w #$5A5A,DATA
                expect_w #$5A5A,REG_VRAMADDR+$10 ; the registers repeat
                bra.w   pass
