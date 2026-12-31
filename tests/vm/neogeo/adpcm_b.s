; ADPCM-B: a tone at several rates, its volume and pan, repeating and ending.

STEPS           equ     6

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
                answer  2,RESULTS+2
                expect_b #0,RESULTS
                expect_b #$80,RESULTS+1
                expect_b #0,RESULTS+2
                bra.w   pass

                .vrom
                dcb.b   256,$08                 ; so that the sample isn't the ROM's first
tone:           .adpcm_b "tone_b.wav"
tone_end:
TONE_B          equ     tone>>8
TONE_B_END      equ     (tone_end-1)>>8

                .mrom
                .z80    "adpcm_b_sound.s"
