; Stand-in for the Amiga Kickstart ROM, for emulator tests (Kickstart itself is not free).
;
; Assemble with `necro -t 68000 -I <dir>`, where <dir> holds program.exe: an AmigaOS hunk
; executable with one code hunk. The ROM copies the hunk to chip RAM at LOAD, applies its
; RELOC32 entries and calls it. The test program then writes its results to RAM.

LOAD    = $20000
STACK   = $40000

        .org    $FC0000, $FFFFFF        ; 256 KiB, mapped at $000000 at reset (overlay)
        dc.l    STACK, reset

reset:
        move.w  #$2700,sr
        move.b  #3,$BFE201              ; CIA-A DDRA: OVL and LED are outputs
        move.b  #2,$BFE001              ; OVL = 0: chip RAM appears at $000000
        lea     $DFF000,a6
        move.w  #$7FFF,$9A(a6)          ; INTENA: all off
        move.w  #$7FFF,$9C(a6)          ; INTREQ: clear
        move.w  #$7FFF,$96(a6)          ; DMACON: all off

        lea     program(pc),a0
        lea     LOAD,a1
        cmp.l   #$3F3,(a0)+             ; HUNK_HEADER
        bne.s   fail
        addq.l  #4,a0                   ; no resident library names
        move.l  (a0)+,d0                ; number of hunks
        addq.l  #8,a0                   ; first and last hunk
        lsl.l   #2,d0
        add.l   d0,a0                   ; hunk sizes
        cmp.l   #$3E9,(a0)+             ; HUNK_CODE
        bne.s   fail
        move.l  (a0)+,d0                ; size in longs
        move.l  a1,a2
        subq.l  #1,d0
.copy:  move.l  (a0)+,(a2)+
        dbra    d0,.copy
        cmp.l   #$3EC,(a0)              ; HUNK_RELOC32?
        bne.s   run
        addq.l  #4,a0
.block: move.l  (a0)+,d0                ; offsets in this block
        beq.s   run
        addq.l  #4,a0                   ; hunk number (always 0 here)
        move.l  a1,d2
        subq.l  #1,d0
.reloc: move.l  (a0)+,d1
        add.l   d2,0(a1,d1.l)
        dbra    d0,.reloc
        bra.s   .block

run:    jsr     (a1)
halt:   bra.s   halt

fail:   move.w  #$0F00,$180(a6)         ; red background
        bra.s   fail

        even
program:
        .incbin "program.exe"
