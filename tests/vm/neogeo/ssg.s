; The SSG: tones, noise, envelopes and their levels, a step after another; its sound is compared by ear's
; proxy, `compare.py --wav`.

STEPS           equ     10

                .include "test.inc"
                .include "sound.inc"

; Each of the Z80's steps sounds for 3 frames
test            bsr.w   z80_ready
                moveq   #$10,d5
.next           move.b  d5,d0
                bsr.w   command
                moveq   #3-1,d4
.frame          move.w  #$100,d0
                bsr.w   wait_raster
                move.w  #$110,d0
                bsr.w   wait_raster
                dbra    d4,.frame
                addq.w  #1,d5
                cmp.w   #$10+STEPS,d5
                bne.s   .next
                bra.w   pass

                .mrom
                .z80    "ssg_sound.s"
