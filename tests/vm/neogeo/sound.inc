; For the test programs with a Z80 part: the 68000's side of driver.inc. Command n makes the Z80 run its test
; n, which answers $80 + n; then the bytes it left are read a half at a time.

; Runs the Z80's test \1 and waits for its end
ask             macro
                move.b  #\1,d0
                bsr.w   command
                endm
; The Z80's result byte \1 goes to \2
answer          macro
                move.w  #\1,d0
                bsr.w   result
                move.b  d0,\2
                endm

; The command in d0, and its answer's wait
command         move.b  d0,REG_SOUND
                add.b   #$80,d0
.wait           move.b  d0,REG_DIPSW
                cmp.b   REG_SOUND,d0
                bne.s   .wait
                rts

; Result d0 (0-15), in d0; changes d1 and d2
result          move.w  d0,d2
                add.w   #$40,d0
                bsr.s   .half
                move.b  d1,-(sp)
                move.w  d2,d0
                add.w   #$50,d0
                bsr.s   .half
                lsl.b   #4,d1
                or.b    (sp)+,d1
                move.b  d1,d0
                rts
; Half d0: in d1. $3F makes the reply another before the next
.half           move.b  d0,REG_SOUND
.value          move.b  REG_SOUND,d1
                cmp.b   #$10,d1
                bcc.s   .value
                move.b  #$3F,d0
                bra.s   command

; The Z80 has set itself up (on the MVS it starts over just before the cartridge does)
z80_ready       cmp.b   #$5A,REG_SOUND
                bne.s   z80_ready
                rts
