; The VDP's FIFO (crates/necro-vm/tests/genesis_programs.rs): 8 words written to VRAM in a row,
; once at the start of an active line and once at the start of a vblank line, timed with the HV
; counter. In the active display only a few slots a line are external, so the FIFO fills and the
; 68000 waits for it; in vblank almost every slot is. The measurements go to $FF0010-$FF001F and
; are only checked to be plausible here; crates/necro-vm/tests/genesis_programs.rs checks this
; machine's values exactly, with BlastEm 1.0's beside them. $FF0000 holds $600D, or the number of
; the first check that failed.
;
;  1  the active line's writes started and ended on the same line
;  2  so did the vblank line's
;  3  the writes took longer in the active display than in vblank
;  4  the times are in plausible ranges: vblank at least 4 H counter steps (the 68000's own
;     clocks), active no more than A0h (less than a line)
;  5  right after the active writes the FIFO is not empty (status bit 9 reads 0)
;  6  the 16 words read back through the data port (the read-ahead) are the ones written

RESULT          equ     $FF0000
ACT_START       equ     $FF0010                 ; HV counter before the active writes
ACT_END         equ     $FF0012                 ; and after them
BLK_START       equ     $FF0014                 ; HV counter before the vblank writes
BLK_END         equ     $FF0016                 ; and after them
ACT_TIME        equ     $FF0018                 ; H counter steps the active writes took
BLK_TIME        equ     $FF001A                 ; and the vblank writes
ACT_STATUS      equ     $FF001C                 ; the status right after the active writes
BLK_STATUS      equ     $FF001E                 ; and after the vblank writes
VDP_DATA        equ     $C00000
VDP_CTRL        equ     $C00004
VDP_HV          equ     $C00008
TIMEOUT         equ     200000

                dc.l    $00FFFE00, start
                dcb.l   62, fault               ; vectors 2-63
                .cartridge
                .cartridge_title "NECRO VM VDP FIFO"

start:          move.w  #$2700,sr
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                lea     VDP_DATA,a0
                lea     VDP_CTRL,a1
                lea     VDP_HV,a2
                move.w  #$8004,(a1)             ; reg 0: HINT off
                move.w  #$8144,(a1)             ; reg 1: display on, VINT off, DMA off, V28
                move.w  #$8C81,(a1)             ; reg 12: H40
                move.w  #$8F02,(a1)             ; auto-increment 2

                moveq   #1,d7                   ; check 1
                move.l  #$40000000,(a1)         ; VRAM write at 0000h
                move.b  #$10,d1                 ; on line 17 (V counter 11h), an active line
                bsr.w   sync
                bsr.w   burst
                bne.w   fail
                movem.w d2-d3,ACT_START
                move.w  d4,ACT_STATUS
                move.w  d5,ACT_TIME

                moveq   #2,d7                   ; check 2
                move.l  #$40100000,(a1)         ; VRAM write at 0010h
                move.b  #$E0,d1                 ; on line 225 (V counter E1h), in vblank
                bsr.w   sync
                bsr.w   burst
                bne.w   fail
                movem.w d2-d3,BLK_START
                move.w  d4,BLK_STATUS
                move.w  d5,BLK_TIME

                moveq   #3,d7                   ; check 3
                move.w  ACT_TIME,d0
                cmp.w   BLK_TIME,d0
                bls.w   fail

                moveq   #4,d7                   ; check 4
                cmp.w   #4,BLK_TIME
                blo.w   fail
                cmp.w   #$A0,ACT_TIME
                bhi.w   fail

                moveq   #5,d7                   ; check 5
                btst    #1,ACT_STATUS           ; bit 9: the high byte's bit 1
                bne.w   fail

                moveq   #6,d7                   ; check 6
                move.l  #$00000000,(a1)         ; VRAM read at 0000h
                moveq   #2-1,d1                 ; the two bursts
.burst:         moveq   #1,d2                   ; each wrote 1, 2, ... 8
.word:          move.w  (a0),d0
                cmp.w   d2,d0
                bne.w   fail
                addq.w  #1,d2
                cmp.w   #9,d2
                bne.s   .word
                dbra    d1,.burst

                move.w  #$600D,RESULT
.done:          bra.s   .done

; Waits for the V counter to read d1, then for it to move on, then for the H counter to wrap
; (the V counter steps in horizontal blanking, at H counter A5h): returns at the start of the
; next line, a few H counter steps in.
sync:           move.l  #TIMEOUT,d6
.wait:          cmp.b   (a2),d1
                beq.s   .on
                subq.l  #1,d6
                bne.s   .wait
                bra.w   fail
.on:            cmp.b   (a2),d1
                beq.s   .on
.blank:         cmp.b   #$A0,1(a2)              ; the H counter
                bhs.s   .blank
                rts

; Writes the words 1 to 8 to the data port. Returns the HV counter before them in d2 and after
; them in d3, the status right after in d4, the H counter steps they took in d5, and Z clear when
; the line changed in between.
burst:          move.w  (a2),d2
                move.w  #1,(a0)
                move.w  #2,(a0)
                move.w  #3,(a0)
                move.w  #4,(a0)
                move.w  #5,(a0)
                move.w  #6,(a0)
                move.w  #7,(a0)
                move.w  #8,(a0)
                move.w  (a2),d3
                move.w  (a1),d4
                moveq   #0,d5
                move.b  d3,d5
                moveq   #0,d0
                move.b  d2,d0
                sub.w   d0,d5                   ; the H counter steps
                move.w  d2,d0
                eor.w   d3,d0
                and.w   #$FF00,d0               ; Z: the same line
                rts

fail:           move.w  d7,RESULT
.fail:          bra.s   .fail
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault
