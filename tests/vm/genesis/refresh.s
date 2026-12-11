; DRAM refresh and the beam's counters (crates/necro-vm/tests/genesis_programs.rs): timed loops
; measured with the HV counter over many lines, and the HV counter read back to back over a few
; lines. The values were measured against BlastEm 1.0 (tools/vm/compare.py --target genesis) and
; are checked exactly by the test; here only that each loop ended where a plausible timing puts it.
; $FF0000 holds $600D, or the number of the first check that failed.
;
; Each loop starts at the beginning of a line (the V counter has just moved on) and runs 2000
; times; the HV counter is read right after it. Without refresh a loop takes exactly its clocks
; (in brackets, a time round), with refresh a little more:
;
;  1  ROM:  nop, nop, nop, dbra from ROM (22 clocks; 4 fetches from ROM)
;  2  RAM:  move.w (a3),d1 from work RAM, dbra (18 clocks; 2 fetches from ROM, 1 read from RAM)
;  3  the same loop as 1 copied to work RAM and run there (4 fetches from RAM)
;  4  none: lsl.l #8,d1, dbra (34 clocks; 2 fetches from ROM in 34)
;  5  128 HV counter reads back to back in H40, 12 clocks apart (move.w (a2),(a4)+), from the
;     start of a line: where the H counter jumps, and where the V counter steps
;  6  the same in H32

RESULT          equ     $FF0000
TIMES           equ     $FF0010                 ; each loop's HV counter: before, after (words)
SWEEP40         equ     $FF0100                 ; check 5's 128 reads
SWEEP32         equ     $FF0200                 ; check 6's 128 reads
RAM_LOOP        equ     $FF0400                 ; check 3's loop, copied
RAM_WORD        equ     $FF0480                 ; check 2's word
VDP_CTRL        equ     $C00004
VDP_HV          equ     $C00008
LOOPS           equ     2000
TIMEOUT         equ     200000

                dc.l    $00FFFE00, start
                dcb.l   62, fault               ; vectors 2-63
                .cartridge
                .cartridge_title "NECRO VM DRAM REFRESH"

start:          move.w  #$2700,sr
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                lea     VDP_CTRL,a1
                lea     VDP_HV,a2
                lea     TIMES,a5
                move.w  #$8004,(a1)             ; reg 0: HINT off
                move.w  #$8104,(a1)             ; reg 1: display off, VINT off, V28
                move.w  #$8C81,(a1)             ; reg 12: H40

                lea     ram_loop,a0             ; check 3's loop into work RAM
                lea     RAM_LOOP,a4
                moveq   #(ram_loop_end-ram_loop)/2-1,d0
.copy:          move.w  (a0)+,(a4)+
                dbra    d0,.copy
                lea     RAM_WORD,a3

                moveq   #1,d7                   ; check 1: from ROM
                bsr.w   sync
                move.w  #LOOPS-1,d0
.rom:           nop
                nop
                nop
                dbra    d0,.rom
                bsr.w   stamp

                moveq   #2,d7                   ; check 2: reads from RAM
                bsr.w   sync
                move.w  #LOOPS-1,d0
.ram:           move.w  (a3),d1
                dbra    d0,.ram
                bsr.w   stamp

                moveq   #3,d7                   ; check 3: run from RAM
                bsr.w   sync
                move.w  #LOOPS-1,d0
                jsr     RAM_LOOP
                bsr.w   stamp

                moveq   #4,d7                   ; check 4: few accesses
                bsr.w   sync
                move.w  #LOOPS-1,d0
.none:          lsl.l   #8,d1
                dbra    d0,.none
                bsr.w   stamp

                moveq   #5,d7                   ; check 5: the HV counter, H40
                lea     SWEEP40,a4
                bsr.w   sweep

                moveq   #6,d7                   ; check 6: the HV counter, H32
                move.w  #$8C00,(a1)             ; reg 12: H32
                lea     SWEEP32,a4
                bsr.w   sweep

                move.w  #$600D,RESULT
.done:          bra.s   .done

; check 3's loop, run from work RAM
ram_loop:       nop
                nop
                nop
                dbra    d0,ram_loop
                rts
ram_loop_end:

; Waits for the V counter to move on: returns at the start of a line, a few H counter steps in,
; with the HV counter it read there in d2.
sync:           move.l  #TIMEOUT,d6
                move.b  (a2),d1
.wait:          move.w  (a2),d2
                cmp.w   #$1000,d2               ; lines 16-47 only, so that a loop ends before vblank
                blo.s   .next
                cmp.w   #$3000,d2               ; nor late in it
                bhs.s   .next
                lsr.w   #8,d2
                cmp.b   d2,d1
                bne.s   .moved
.next:          move.b  d2,d1
                subq.l  #1,d6
                bne.s   .wait
                addq.l  #4,sp
                bra.w   fail
.moved:         move.w  (a2),d2
                rts

; Stores the HV counter at sync (d2) and now; fails unless 2000 times round took 40 to 200 lines.
stamp:          move.w  (a2),d3
                move.w  d2,(a5)+
                move.w  d3,(a5)+
                move.w  d3,d4
                lsr.w   #8,d4
                lsr.w   #8,d2
                sub.w   d2,d4                   ; the lines it took
                cmp.w   #40,d4
                blo.s   .bad
                cmp.w   #200,d4
                bhi.s   .bad
                rts
.bad:           addq.l  #4,sp
                bra.w   fail

; Reads the HV counter 128 times, 12 clocks apart, from the start of a line into (a4); fails
; unless the V counter moved on at least twice.
sweep:          bsr.w   sync
                .repeat 128
                move.w  (a2),(a4)+
                .endrepeat
                move.b  -256(a4),d0             ; the first read's V
                move.b  -2(a4),d1               ; and the last's
                sub.b   d0,d1
                cmp.b   #2,d1
                blo.w   fail
                rts

fail:           move.w  d7,RESULT
.fail:          bra.s   .fail
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault
