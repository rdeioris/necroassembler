; The 68000's exceptions on the Mega Drive (crates/necro-vm/tests/genesis_programs.rs). Each handler
; keeps its vector number, the SR and PC it found on the stack and a count; the program checks them.
; $FF0000 holds $600D, or the number of the first check that failed.
;
;  1  TRAP #5: vector 37, the PC after the TRAP, the SR as it was
;  2  CHK: in bounds nothing happens; 10 against a bound of 5 takes vector 6, the PC after the CHK
;  3  DIVU by zero: vector 5, the dividend left alone, the PC of the next instruction stacked (the
;     MC68000 manual; how far past the DIVU it is also goes to DIV_PC_OFF)
;  4  ILLEGAL: vector 4, the PC of the ILLEGAL itself (the handler steps over it)
;  5  line A ($A123): vector 10, the PC of the instruction itself
;  6  privilege violation: MOVE to SR in user mode takes vector 8 with the PC of the MOVE and the
;     user mode SR; the handler steps over it and returns to supervisor mode
;  7  address error: MOVE.W from an odd address; its 7-word frame checked word by word: the access
;     (IR's bits 15-5, read, an instruction's access, supervisor data: $3015), the address, the
;     instruction ($3010) and the SR; how far past the MOVE the stacked PC is goes to
;     ODD_PC_OFF, for the test to check. The handler goes on at after_odd either way
;  8  VINT: the main loop reads the HV counter over and over; the level 6 handler reads it first
;     thing and keeps both (stored, not checked here: crates/necro-vm/tests/genesis_programs.rs
;     checks them, measured against BlastEm 1.0)
;  9  trace: T set over three instructions; the handler sees the PC after each, and clears T in
;     the third one's stacked SR

RESULT          equ     $FF0000
VEC             equ     $FF0010                 ; the last handler's vector number (word)
STACKED_SR      equ     $FF0012                 ; the SR it found on the stack (word)
STACKED_PC      equ     $FF0014                 ; the PC it found on the stack (long)
COUNT           equ     $FF0018                 ; exceptions taken (word)
FRAME           equ     $FF0020                 ; the address error's 7 words
TRACES          equ     $FF0030                 ; the PCs the trace handler found (3 longs)
NTRACE          equ     $FF003C
HV_LOOP         equ     $FF0040                 ; the last HV the main loop read before VINT
HV_HANDLER      equ     $FF0042                 ; the HV the VINT handler read first thing
VINTS           equ     $FF0044
DIV_PC          equ     $FF0046                 ; the PC the division by zero stacked (long)
DIV_PC_OFF      equ     $FF004A                 ; DIV_PC - at_div (word)
ODD_PC_OFF      equ     $FF004C                 ; the address error's PC - at_odd (word)
ODD             equ     $FF0101
USER_STACK      equ     $FFF000
VDP_CTRL        equ     $C00004
VDP_HV          equ     $C00008

                dc.l    $00FFFE00, start
                dc.l    fault                   ; 2: bus error
                dc.l    h_address               ; 3
                dc.l    h_illegal               ; 4
                dc.l    h_zero                  ; 5
                dc.l    h_chk                   ; 6
                dc.l    fault                   ; 7: TRAPV
                dc.l    h_privilege             ; 8
                dc.l    h_trace                 ; 9
                dc.l    h_linea                 ; 10
                dcb.l   19, fault               ; 11-29
                dc.l    h_vint                  ; 30: level 6 autovector
                dc.l    fault                   ; 31
                dcb.l   5, fault                ; 32-36: TRAP #0-#4
                dc.l    h_trap5                 ; 37: TRAP #5
                dcb.l   26, fault               ; 38-63
                .cartridge
                .cartridge_title "NECRO VM EXCEPTIONS"

start:          move.w  #$2700,sr
                clr.w   COUNT
                clr.w   NTRACE
                clr.w   VINTS

                moveq   #1,d7                   ; check 1: TRAP
                trap    #5
after_trap:     cmp.w   #37,VEC
                bne.w   fail
                cmp.l   #after_trap,STACKED_PC
                bne.w   fail
                cmp.w   #$2700,STACKED_SR
                bne.w   fail
                cmp.w   #1,COUNT
                bne.w   fail

                moveq   #2,d7                   ; check 2: CHK
                moveq   #3,d0
                moveq   #5,d1
                chk.w   d1,d0                   ; 0 <= 3 <= 5: nothing
                cmp.w   #1,COUNT
                bne.w   fail
                moveq   #10,d0
                chk.w   d1,d0
after_chk:      cmp.w   #6,VEC
                bne.w   fail
                cmp.l   #after_chk,STACKED_PC
                bne.w   fail
                cmp.w   #2,COUNT
                bne.w   fail

                moveq   #3,d7                   ; check 3: divide by zero
                move.l  #1234,d0
                moveq   #0,d1
at_div:         divu.w  d1,d0
after_div:      cmp.w   #5,VEC
                bne.w   fail
                cmp.l   #1234,d0                ; the dividend left alone
                bne.w   fail
                cmp.w   #3,COUNT
                bne.w   fail
                move.l  DIV_PC,d2
                sub.l   #at_div,d2
                move.w  d2,DIV_PC_OFF
                cmp.l   #after_div,DIV_PC
                bne.w   fail

                moveq   #4,d7                   ; check 4: ILLEGAL
at_illegal:     illegal
                cmp.w   #4,VEC
                bne.w   fail
                cmp.l   #at_illegal,STACKED_PC
                bne.w   fail

                moveq   #5,d7                   ; check 5: line A
at_linea:       dc.w    $A123
                cmp.w   #10,VEC
                bne.w   fail
                cmp.l   #at_linea,STACKED_PC
                bne.w   fail

                moveq   #6,d7                   ; check 6: privilege violation
                lea     USER_STACK,a0
                move.l  a0,usp
                andi.w  #$DFFF,sr               ; to user mode
at_priv:        move.w  #$2700,sr               ; not allowed there
                move.w  sr,d0                   ; the handler sent us back in supervisor mode
                btst    #13,d0
                beq.w   fail
                cmp.w   #8,VEC
                bne.w   fail
                cmp.l   #at_priv,STACKED_PC
                bne.w   fail
                cmp.w   #$0700,STACKED_SR
                bne.w   fail
                move.w  #$2700,sr

                moveq   #7,d7                   ; check 7: address error
                lea     ODD,a0
                move.w  #$2700,sr               ; the flags clear
at_odd:         move.w  (a0),d0
after_odd:      cmp.w   #3,VEC
                bne.w   fail
                lea     FRAME,a1
                cmp.w   #$3015,(a1)+            ; IR's bits 15-5, read, instruction, FC 5
                bne.w   fail
                cmp.l   #ODD,(a1)+
                bne.w   fail
                cmp.w   #$3010,(a1)+            ; move.w (a0),d0
                bne.w   fail
                cmp.w   #$2700,(a1)+
                bne.w   fail
                move.l  (a1)+,d0
                sub.l   #at_odd,d0
                move.w  d0,ODD_PC_OFF

                moveq   #8,d7                   ; check 8: VINT, timed with the HV counter
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                lea     VDP_CTRL,a1
                move.w  #$8C81,(a1)             ; reg 12: H40
                move.w  #$8164,(a1)             ; reg 1: display on, VINT on
                lea     VDP_HV,a2
                move.w  #$2500,sr               ; level 6 let through
.wait:          move.w  (a2),d6
                tst.w   VINTS
                beq.s   .wait
                move.w  #$2700,sr
                move.w  #$8144,(a1)             ; VINT off

                moveq   #9,d7                   ; check 9: trace
                moveq   #0,d0
                move.w  #$A700,sr               ; T on: the next instructions are traced
                moveq   #1,d0
trace_2:        moveq   #2,d0
trace_3:        moveq   #3,d0
trace_4:        cmp.w   #3,NTRACE
                bne.w   fail
                lea     TRACES,a1
                cmp.l   #trace_2,(a1)+
                bne.w   fail
                cmp.l   #trace_3,(a1)+
                bne.w   fail
                cmp.l   #trace_4,(a1)+
                bne.w   fail
                move.w  sr,d0
                btst    #15,d0
                bne.w   fail

                move.w  #$600D,RESULT
.done:          bra.s   .done
fail:           move.w  d7,RESULT
.done:          bra.s   .done
fault:          move.w  #$FA17,RESULT
.done:          bra.s   .done

; the handlers that return to the next instruction: TRAP and CHK; the division by zero's goes on
; at after_div whatever PC was stacked
h_zero:         move.w  #5,VEC
                move.w  (sp),STACKED_SR
                move.l  2(sp),STACKED_PC
                move.l  2(sp),DIV_PC
                addq.w  #1,COUNT
                move.l  #after_div,2(sp)
                rte
h_trap5:        move.w  #37,VEC
                bra.s   record
h_chk:          move.w  #6,VEC
record:         move.w  (sp),STACKED_SR
                move.l  2(sp),STACKED_PC
                addq.w  #1,COUNT
                rte

; the handlers that step over the instruction they stopped at
h_illegal:      move.w  #4,VEC
                move.w  (sp),STACKED_SR
                move.l  2(sp),STACKED_PC
                addq.l  #2,2(sp)
                rte
h_linea:        move.w  #10,VEC
                move.w  (sp),STACKED_SR
                move.l  2(sp),STACKED_PC
                addq.l  #2,2(sp)
                rte
h_privilege:    move.w  #8,VEC
                move.w  (sp),STACKED_SR
                move.l  2(sp),STACKED_PC
                addq.l  #4,2(sp)                ; move.w #imm,sr is 4 bytes
                ori.w   #$2000,(sp)             ; back in supervisor mode
                rte

; the address error's frame is 7 words: the access, the address (long), the instruction, the SR
; and the PC (long). It is kept, the first 4 words dropped, and RTE goes on at after_odd
h_address:      move.w  #3,VEC
                move.l  (sp),FRAME
                move.l  4(sp),FRAME+4
                move.l  8(sp),FRAME+8
                move.w  12(sp),FRAME+12
                move.l  #after_odd,10(sp)
                addq.l  #8,sp
                rte

h_trace:        movem.l d0/a0,-(sp)
                move.w  NTRACE,d0
                lsl.w   #2,d0
                lea     TRACES,a0
                move.l  8+2(sp),(a0,d0.w)       ; the PC under the two registers and the SR
                addq.w  #1,NTRACE
                cmp.w   #3,NTRACE
                bne.s   .on
                andi.w  #$7FFF,8(sp)            ; T off in the SR RTE restores
.on:            movem.l (sp)+,d0/a0
                rte

h_vint:         move.w  VDP_HV,HV_HANDLER
                move.w  d6,HV_LOOP
                addq.w  #1,VINTS
                rte
