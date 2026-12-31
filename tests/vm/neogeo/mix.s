; All fourteen channels at once: four of FM with the LFO, three of the SSG with its noise and envelope, six of
; ADPCM-A and ADPCM-B. The replay's test plays it.

                .include "test.inc"
                .include "sound.inc"

test            bsr.w   z80_ready
                ask     $10
                bra.w   pass

                .vrom
tone:           .adpcm_a "tone_a.wav"
tone_end:
long:           .adpcm_b "tone_b.wav"
long_end:
TONE_A          equ     tone>>8
TONE_A_END      equ     (tone_end-1)>>8
TONE_B          equ     long>>8
TONE_B_END      equ     (long_end-1)>>8

                .mrom
                .z80    "mix_sound.s"
