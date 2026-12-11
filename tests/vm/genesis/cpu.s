; 68000 checks for the debugger's machine (crates/necro-vm/tests/genesis_programs.rs): each check
; compares a result with its expected value; at the end $FF0000 holds $600D, or the number of the
; first check that failed.
;
;  1  CRC-16/CCITT of "123456789": move.b (a0)+, lsl, eor, add, bcc, two dbra loops
;  2  mulu and divu: 1234 * 56, then / 100 with its remainder
;  3  muls and divs with negatives: -300 * 25, then / -7 (the remainder takes the dividend's sign)
;  4  movem.l d0-d7/a0-a6 through -(sp) and back through (sp)+, the stack pointer restored
;  5  abcd and sbcd, with the decimal carry out of $99 + 1
;  6  asl (V when the sign changes), lsr (C), rol.l, roxr with X shifted in
;  7  bset, bclr and btst on a byte in memory, the bit number from a register taken modulo 8
;  8  scc: seq, sne, slt and shi after compares
;  9  link and unlk: the frame, its link and the stack pointer restored
; 10  jsr through an address register, bsr and an absolute jsr, rts, and a jmp table
; 11  add.l/addx.l and sub.l/subx.l over 64 bits, the carry going through X
; 12  tas: the flags from the byte it read (tas.s checks that its write is lost on the Mega Drive)
; 13  asr.b, asr.w and asr.l of a negative operand by a register count at and past the width: all ones, and
;     C and X set, the last bit shifted out being the sign (each SR and result kept from $FF0110)

RESULT          equ     $FF0000
SCRATCH         equ     $FF0100

                dc.l    $00FFFE00, start
                dcb.l   62, fault
                .cartridge
                .cartridge_title "NECRO VM CPU CHECKS"

start:          move.w  #$2700,sr
                moveq   #1,d7                   ; check 1: CRC-16/CCITT of "123456789"
                lea     text(pc),a0
                moveq   #9-1,d6
                move.w  #$FFFF,d0
.byte:          move.b  (a0)+,d1
                lsl.w   #8,d1
                eor.w   d1,d0
                moveq   #7,d2
.bit:           add.w   d0,d0
                bcc.s   .nox
                eor.w   #$1021,d0
.nox:           dbra    d2,.bit
                dbra    d6,.byte
                cmp.w   #$29B1,d0
                bne.w   fail

                moveq   #2,d7                   ; check 2: mulu and divu
                move.w  #1234,d0
                mulu    #56,d0                  ; 69104
                cmp.l   #$00010DF0,d0
                bne.w   fail
                divu    #100,d0                 ; 691, remainder 4
                cmp.l   #$000402B3,d0
                bne.w   fail

                moveq   #3,d7                   ; check 3: muls and divs with negatives
                move.w  #-300,d0
                muls    #25,d0                  ; -7500
                cmp.l   #-7500,d0
                bne.w   fail
                divs    #-7,d0                  ; 1071, remainder -3
                cmp.l   #$FFFD042F,d0
                bne.w   fail

                moveq   #1,d0                   ; check 4: movem.l through the stack
                moveq   #2,d1
                moveq   #3,d2
                moveq   #4,d3
                moveq   #5,d4
                moveq   #6,d5
                moveq   #7,d6
                moveq   #8,d7
                movea.l #9,a0
                movea.l #10,a1
                movea.l #11,a2
                movea.l #12,a3
                movea.l #13,a4
                movea.l #14,a5
                movea.l #15,a6
                movem.l d0-d7/a0-a6,-(sp)
                moveq   #0,d0
                moveq   #0,d1
                moveq   #0,d2
                moveq   #0,d3
                moveq   #0,d4
                moveq   #0,d5
                moveq   #0,d6
                moveq   #0,d7
                suba.l  a0,a0
                suba.l  a1,a1
                suba.l  a2,a2
                suba.l  a3,a3
                suba.l  a4,a4
                suba.l  a5,a5
                suba.l  a6,a6
                movem.l (sp)+,d0-d7/a0-a6
                add.l   d1,d0
                add.l   d2,d0
                add.l   d3,d0
                add.l   d4,d0
                add.l   d5,d0
                add.l   d6,d0
                add.l   d7,d0
                add.l   a0,d0
                add.l   a1,d0
                add.l   a2,d0
                add.l   a3,d0
                add.l   a4,d0
                add.l   a5,d0
                add.l   a6,d0
                moveq   #4,d7
                cmp.l   #120,d0                 ; 1 + 2 + ... + 15
                bne.w   fail
                cmpa.l  #$00FFFE00,sp
                bne.w   fail

                moveq   #5,d7                   ; check 5: abcd and sbcd
                move.w  #0,ccr
                moveq   #$19,d0
                moveq   #$23,d1
                abcd    d1,d0                   ; $42, no carry
                bcs.w   fail
                moveq   #$15,d1
                sbcd    d1,d0                   ; $27
                cmp.b   #$27,d0
                bne.w   fail
                move.b  #$99,d2
                moveq   #1,d3
                move.w  #0,ccr
                abcd    d3,d2                   ; $00, carry
                bcc.w   fail
                tst.b   d2
                bne.w   fail

                moveq   #6,d7                   ; check 6: shifts and rotates
                move.w  #$4000,d0
                asl.w   #1,d0                   ; $8000: the sign changed
                bvc.w   fail
                bcs.w   fail
                cmp.w   #$8000,d0
                bne.w   fail
                move.b  #$81,d1
                lsr.b   #1,d1                   ; $40, bit 0 into C
                bcc.w   fail
                cmp.b   #$40,d1
                bne.w   fail
                move.l  #$12345678,d2
                rol.l   #4,d2
                cmp.l   #$23456781,d2
                bne.w   fail
                moveq   #2,d3
                move.w  #$10,ccr                ; X set
                roxr.w  #1,d3                   ; X into bit 15, bit 0 (clear) into C and X
                bcs.w   fail
                cmp.l   #$00008001,d3
                bne.w   fail

                moveq   #7,d7                   ; check 7: bit operations on memory
                lea     SCRATCH,a0
                clr.b   (a0)
                bset    #3,(a0)
                bne.w   fail                    ; Z: the bit was clear
                bset    #7,(a0)
                btst    #3,(a0)
                beq.w   fail
                bclr    #3,(a0)
                beq.w   fail                    ; it was set
                moveq   #9,d0
                btst    d0,(a0)                 ; bit 9 of a byte is bit 1
                bne.w   fail
                cmp.b   #$80,(a0)
                bne.w   fail

                moveq   #8,d7                   ; check 8: scc
                moveq   #5,d0
                cmp.w   #5,d0
                seq     d1
                sne     d2
                cmp.w   #6,d0
                slt     d3
                shi     d4
                cmp.b   #$FF,d1
                bne.w   fail
                tst.b   d2
                bne.w   fail
                cmp.b   #$FF,d3
                bne.w   fail
                tst.b   d4
                bne.w   fail

                moveq   #9,d7                   ; check 9: link and unlk
                move.l  sp,d0
                movea.l #$12345678,a6
                link    a6,#-8
                move.l  a6,d1
                sub.l   sp,d1
                cmp.l   #8,d1                   ; 8 bytes of locals below the frame
                bne.w   fail
                cmp.l   #$12345678,(a6)         ; the old a6, pushed
                bne.w   fail
                unlk    a6
                cmpa.l  #$12345678,a6
                bne.w   fail
                cmp.l   sp,d0
                bne.w   fail

                moveq   #10,d7                  ; check 10: subroutines and a jump table
                moveq   #0,d1
                lea     add3(pc),a0
                jsr     (a0)
                bsr.w   add3
                jsr     add3
                cmp.w   #9,d1
                bne.w   fail
                moveq   #4,d2                   ; the second entry
                jmp     .table(pc,d2.w)
.table:         bra.w   .entry0
                bra.w   .entry1
                bra.w   .entry2
.entry0:        moveq   #$10,d3
                bra.s   .chosen
.entry1:        moveq   #$11,d3
                bra.s   .chosen
.entry2:        moveq   #$12,d3
.chosen:        cmp.b   #$11,d3
                bne.w   fail

                moveq   #11,d7                  ; check 11: 64-bit add and subtract
                moveq   #1,d0
                moveq   #-1,d1                  ; d0:d1 = $1_FFFFFFFF
                moveq   #0,d2
                moveq   #1,d3                   ; d2:d3 = 1
                add.l   d3,d1
                addx.l  d2,d0                   ; $2_00000000
                cmp.l   #2,d0
                bne.w   fail
                tst.l   d1
                bne.w   fail
                sub.l   d3,d1
                subx.l  d2,d0                   ; back to $1_FFFFFFFF
                cmp.l   #1,d0
                bne.w   fail
                cmp.l   #-1,d1
                bne.w   fail

                moveq   #12,d7                  ; check 12: tas
                lea     SCRATCH,a0
                clr.b   (a0)
                tas     (a0)                    ; read $00: Z, not N
                bne.w   fail
                bmi.w   fail
                move.b  #$80,(a0)
                tas     (a0)                    ; read $80: N, not Z
                bpl.w   fail
                beq.w   fail
                moveq   #1,d0
                tas     d0
                cmp.b   #$81,d0
                bne.w   fail

                moveq   #13,d7                  ; check 13: asr by a count at and past the width
                lea     SCRATCH+$10,a0          ; each SR, then the result
                moveq   #8,d1
                bsr.w   asrb
                moveq   #9,d1
                bsr.w   asrb
                moveq   #40,d1
                bsr.w   asrb
                moveq   #16,d1
                bsr.w   asrw
                moveq   #17,d1
                bsr.w   asrw
                moveq   #40,d1
                bsr.w   asrw
                moveq   #32,d1
                bsr.w   asrl
                moveq   #33,d1
                bsr.w   asrl
                moveq   #40,d1
                bsr.w   asrl
                moveq   #63,d1
                bsr.w   asrl
                moveq   #$40,d0                 ; a positive byte past the width: 0, C and X clear
                move.w  #$10,ccr
                asr.b   d1,d0
                move.w  sr,(a0)+
                move.l  d0,(a0)+
                lea     SCRATCH+$10,a0
                moveq   #10-1,d2
.asr:           cmp.w   #$2719,(a0)+            ; X, N and C
                bne.w   fail
                cmp.l   #-1,(a0)+
                bne.w   fail
                dbra    d2,.asr
                cmp.w   #$2704,(a0)+            ; Z only
                bne.w   fail
                tst.l   (a0)+
                bne.w   fail

                move.w  #$600D,RESULT
.done:          bra.s   .done
fail:           move.w  d7,RESULT
.done:          bra.s   .done
fault:          move.w  #$FA17,RESULT
.done:          bra.s   .done
add3:           addq.w  #3,d1
                rts
asrb:           moveq   #-128,d0                ; $80 in the low byte
                move.w  #0,ccr
                asr.b   d1,d0
                move.w  sr,(a0)+
                move.l  d0,(a0)+
                rts
asrw:           move.l  #$FFFF8000,d0
                move.w  #0,ccr
                asr.w   d1,d0
                move.w  sr,(a0)+
                move.l  d0,(a0)+
                rts
asrl:           move.l  #$80000000,d0
                move.w  #0,ccr
                asr.l   d1,d0
                move.w  sr,(a0)+
                move.l  d0,(a0)+
                rts
text:           dc.b    "123456789"
