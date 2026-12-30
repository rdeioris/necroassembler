; What no document says, for a reference to answer: the values are left in RESULTS and not judged.
;   RESULTS      REG_LSPCMODE's bits 6-3
;   RESULTS+2,3  the YM2610's status after a write of 28: its address, its data
;   RESULTS+4,5  ADPCM-B started again half-way, 3/4 of a length on: its end flag, then after half a one more
;   RESULTS+6,7  the same for ADPCM-A's channel 1
;   RESULTS+8    to +11: how many of seven reads after a data write are busy: the FM's, the SSG's, ADPCM-B's, ADPCM-A's

                .include "test.inc"
                .include "sound.inc"

test            bsr.w   z80_ready
                move.w  REG_LSPCMODE,d0
                and.w   #$78,d0
                move.w  d0,RESULTS
                ask     $10
                ask     $11
                ask     $12
                answer  0,RESULTS+2
                answer  1,RESULTS+3
                answer  2,RESULTS+4
                answer  3,RESULTS+5
                answer  4,RESULTS+6
                answer  5,RESULTS+7
                answer  6,RESULTS+8
                answer  7,RESULTS+9
                answer  8,RESULTS+10
                answer  9,RESULTS+11
                bra.w   pass

                .vrom
                dcb.b   256,$08
tone_a:         .adpcm_a "tone_a.wav"
tone_a_end:
                .align  256
tone_b:         .adpcm_b "tone_b.wav"
tone_b_end:
TONE_A          equ     tone_a>>8
TONE_A_END      equ     (tone_a_end-1)>>8
TONE_B          equ     tone_b>>8
TONE_B_END      equ     (tone_b_end-1)>>8

                .mrom
                .z80    "edges_sound.s"
