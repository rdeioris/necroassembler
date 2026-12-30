; Palette RAM: two banks of 8 KB behind the same addresses, repeating up to $7FFFFF; a byte goes to both
; halves of its word.

                include "test.inc"

test            move.b  d0,REG_PALBANK0
                move.w  #$1234,PALETTES+$20
                move.b  d0,REG_PALBANK1
                expect_w #$8000,PALETTES+$20    ; as the system ROM left it
                move.w  #$4321,PALETTES+$20
                expect_w #$4321,$7FE020
                move.b  d0,REG_PALBANK0
                expect_w #$1234,PALETTES+$20
                expect_w #$1234,$402020
                move.b  #$5A,PALETTES+$20
                expect_w #$5A5A,PALETTES+$20
                move.b  #$A5,PALETTES+$21
                expect_w #$A5A5,PALETTES+$20
                move.w  #$0F0F,BACKDROP
                expect_w #$0F0F,PALETTES+$1FFE
                bra.w   pass
