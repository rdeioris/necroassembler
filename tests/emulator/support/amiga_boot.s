; Stand-in for the Amiga Kickstart ROM, for emulator tests (Kickstart itself is not free).
;
; Assemble with `necro -t 68000 -I <dir>`, where <dir> holds program.exe: an AmigaOS hunk
; executable. The ROM puts its hunks one after the other in chip RAM from LOAD (copying code
; and data, clearing bss), applies the RELOC32 entries and calls the first hunk. The test
; program then writes its results to RAM.
;
; The program starts in user mode, as under AmigaOS, with its stack at USTACK. To reach
; supervisor mode it takes an exception (the examples use `trap #0`).

LOAD    = $20000
HUNKS   = $1F000                        ; load address of each hunk
SSTACK  = $80000                        ; supervisor stack: the top of chip RAM
USTACK  = $7F000                        ; the program's (user) stack, 4 KiB below

        .org    $FC0000, $FFFFFF        ; 256 KiB, mapped at $000000 at reset (overlay)
        dc.l    SSTACK, reset

reset:
        move.w  #$2700,sr
        move.b  #3,$BFE201              ; CIA-A DDRA: OVL and LED are outputs
        move.b  #2,$BFE001              ; OVL = 0: chip RAM appears at $000000
        lea     $DFF000,a6
        move.w  #$7FFF,$9A(a6)          ; INTENA: all off
        move.w  #$7FFF,$9C(a6)          ; INTREQ: clear
        move.w  #$7FFF,$96(a6)          ; DMACON: all off

        lea     program(pc),a0
        cmp.l   #$3F3,(a0)+             ; HUNK_HEADER
        bne     fail
        addq.l  #4,a0                   ; no resident library names
        move.l  (a0)+,d7                ; number of hunks
        addq.l  #8,a0                   ; first and last hunk
        lea     HUNKS,a3
        move.l  #LOAD,d1
        move.l  d7,d0
        subq.l  #1,d0
.sizes: move.l  d1,(a3)+                ; hunks follow each other
        move.l  (a0)+,d2
        and.l   #$3FFFFFFF,d2           ; size in longs, without the memory flags
        lsl.l   #2,d2
        add.l   d2,d1
        dbra    d0,.sizes

        lea     HUNKS,a3
.hunk:  move.l  (a3)+,a1                ; a1 = where this hunk goes
        move.l  (a0)+,d0                ; hunk type
        move.l  (a0)+,d1                ; size in longs
        move.l  a1,a2
        cmp.l   #$3EB,d0                ; HUNK_BSS
        beq.s   .clear
        cmp.l   #$3E9,d0                ; HUNK_CODE
        beq.s   .copy
        cmp.l   #$3EA,d0                ; HUNK_DATA
        bne.s   fail
.copy:  bra.s   .cnext
.cloop: move.l  (a0)+,(a2)+
.cnext: dbra    d1,.cloop
        bra.s   .tail
.clear: bra.s   .znext
.zloop: clr.l   (a2)+
.znext: dbra    d1,.zloop
.tail:  move.l  (a0)+,d0
        cmp.l   #$3F2,d0                ; HUNK_END
        beq.s   .next
        cmp.l   #$3EC,d0                ; HUNK_RELOC32
        bne.s   fail
.block: move.l  (a0)+,d0                ; offsets in this block
        beq.s   .tail
        move.l  (a0)+,d2                ; the hunk they point into
        lsl.l   #2,d2
        lea     HUNKS,a4
        move.l  0(a4,d2.l),d2
        bra.s   .rnext
.reloc: move.l  (a0)+,d1
        add.l   d2,0(a1,d1.l)
.rnext: dbra    d0,.reloc
        bra.s   .block
.next:  subq.l  #1,d7
        bne.s   .hunk
        move.l  HUNKS,a1

run:    lea     USTACK,a0
        move.l  a0,usp
        move.w  #$0000,sr               ; user mode, as AmigaOS starts a program
        jsr     (a1)
halt:   bra.s   halt

fail:   move.w  #$0F00,$180(a6)         ; red background
        bra.s   fail

        even
program:
        .incbin "program.exe"

; The 68000 reads an interrupt's vector number from the top of memory, which on an A500 is
; the end of the ROM: Kickstart keeps the autovector numbers 24-31 there, for levels 0-7.
        .goto   $FFFFF0
        dc.w    $18, $19, $1A, $1B, $1C, $1D, $1E, $1F
