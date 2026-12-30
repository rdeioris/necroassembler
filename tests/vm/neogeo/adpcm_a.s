; ADPCM-A: a tone on its channels, volumes, pans, the end flags, and a level past 12 bits.

STEPS           equ     9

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
                answer  0,RESULTS
                answer  1,RESULTS+1
                expect_b #1,RESULTS             ; channel 2's flag is masked
                expect_b #0,RESULTS+1
                bra.w   pass

                .vrom
tone:           .adpcm_a "tone_a.wav"
tone_end:
climb:          dcb.b   256,$33
climb_end:
TONE_A          equ     tone>>8
TONE_A_END      equ     (tone_end-1)>>8
CLIMB           equ     climb>>8

                .mrom
                .z80    "adpcm_a_sound.s"
