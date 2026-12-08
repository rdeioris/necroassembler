; TAS on the Mega Drive (crates/necro-vm/tests/genesis_programs.rs): the 68000 reads the byte, sets
; the flags from it, and writes it back with bit 7 set in one read-modify-write cycle; the Mega
; Drive's work RAM does not take that write, so the byte in memory stays as it was read. On a
; data register TAS works as everywhere. $FF0000 holds $600D, or the number of the first check that
; failed; the bytes are left at $FF0010-$FF0013 for the test to look at.
;
;  1  TAS of $00 in work RAM: Z set, N clear, the byte still $00 (not $80)
;  2  TAS of $41: neither Z nor N, V and C cleared, the byte still $41
;  3  TAS of $80: N set, Z clear (the flags only: the byte is $80 whether the write lands or not)
;  4  TAS through the RAM's mirror at $E00000: the byte still $00
;  5  TAS of a data register: bit 7 set, the flags from the old value

RESULT          equ     $FF0000
BYTES           equ     $FF0010
MIRROR          equ     $E00013                 ; BYTES + 3, in the mirror

                dc.l    $00FFFE00, start
                dcb.l   62, fault
                .cartridge
                .cartridge_title "NECRO VM TAS"

start:          move.w  #$2700,sr
                lea     BYTES,a0
                move.l  #$00418000,(a0)         ; $00, $41, $80, $00

                moveq   #1,d7                   ; check 1
                move.w  #$000F,ccr              ; N, Z, V and C all set before
                tas     (a0)
                bne.w   fail                    ; Z: it read $00
                bmi.w   fail
                bvs.w   fail
                bcs.w   fail
                tst.b   (a0)
                bne.w   fail                    ; the write of $80 was lost

                moveq   #2,d7                   ; check 2
                move.w  #$000F,ccr
                tas     1(a0)
                beq.w   fail
                bmi.w   fail
                bvs.w   fail
                bcs.w   fail
                cmp.b   #$41,1(a0)
                bne.w   fail

                moveq   #3,d7                   ; check 3
                move.w  #$0000,ccr
                tas     2(a0)
                bpl.w   fail
                beq.w   fail
                cmp.b   #$80,2(a0)
                bne.w   fail

                moveq   #4,d7                   ; check 4
                tas     MIRROR
                bne.w   fail
                tst.b   3(a0)
                bne.w   fail

                moveq   #5,d7                   ; check 5
                moveq   #$41,d0
                tas     d0
                bmi.w   fail                    ; the flags from $41
                beq.w   fail
                cmp.l   #$000000C1,d0
                bne.w   fail

                move.w  #$600D,RESULT
.done:          bra.s   .done
fail:           move.w  d7,RESULT
.done:          bra.s   .done
fault:          move.w  #$FA17,RESULT
.done:          bra.s   .done
