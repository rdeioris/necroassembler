; The YM2612's status, busy flag and timers, measured from the 68000 and from the Z80
; (crates/necro-vm/tests/genesis_programs.rs; tools/vm/compare.py --target genesis compares the
; results with MAME's and BlastEm's, and timing.rs has what they settled). Nothing here is a
; pass or fail: the measurements are left in work RAM, and $FF0000 holds $600D at the end.
;
; The 68000 holds the Z80's bus (the Z80 in reset) for the first part:
;
;  $FF0010  32 status bytes read back to back (12 clocks apart) after a data write to port 0
;  $FF0030  the same after a data write to port 1 ($A04003)
;  $FF0050  the same after an address write only
;  $FF0100  as $FF0010 with 1, 2 and 3 NOPs (4 clocks each) between the write and the first
;           read, at $FF0100, $FF0120 and $FF0140: the busy flag's end to 4 clocks
;  $FF0070  the status read at $A04000, $A04001, $A04002 and $A04003 right after a data write
;  $FF0074  the same with both timers' flags up and the chip no longer busy
;  $FF0080  timer A from its load to its first overflow, as polling loops of 26 clocks, for
;           loads 1023, 1022, 1020, 1000 and 924 (a word each); each load is written right after
;           timer B's overflow, so at the same point in a sample every time
;  $FF0090  timer A from one overflow to the next (load 1000), in the same loops
;  $FF00A0  timer B ($26 = $FF: 16 samples a count) from its load to its first overflow, the
;           load written 0, 4, 8 and 12 samples after one of its overflows (a word each): the
;           same count each time if its divider of 16 starts again on a load
;  $FF00A8  the same with $26 = $FE (32 samples), 0 samples after
;
; Then the Z80 runs the program below (the 68000 lets go of the bus) and the 68000 copies its
; results ($1000-$101F of its RAM) to $FF00C0 once it has written $A5 at $101F:
;
;  $FF00C0  16 status bytes read back to back (18 T-states apart) after the Z80's data write
;  $FF00D0  the status read at $4000, $4001, $4002 and $4003 right after a data write
;  $FF00D4  timer A (load 1000) from its load to its first overflow, as polling loops of 30
;           T-states (a little-endian word)
;  $FF00D6  the status at $4000-$4003 with timer A's flag up and the chip not busy
;  $FF00DA  loops (a byte each) of `inc bc; ld (de),a; bit 0,(hl); jr z` (37 T-states) in timer A's 24 samples,
;           DE at the Z80's RAM, then at the PSG ($7F11): what a PSG write costs the Z80

RESULT          equ     $FF0000
BUSREQ          equ     $A11100
RESET           equ     $A11200
Z80_RAM         equ     $A00000
YM              equ     $A04000

                dc.l    $00FFFE00, start
                dcb.l   62, fault
                .cartridge
                .cartridge_title "NECRO VM YM TIMERS"

start:          move.w  #$2700,sr
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                move.w  #$0100,BUSREQ           ; the Z80's bus, the Z80 and the YM2612 out of reset
                move.w  #$0100,RESET
.grant:         btst    #0,BUSREQ
                bne.s   .grant
                lea     YM,a4
                move.w  #$2730,d0               ; timers stopped, flags reset
                bsr     ym0

; ---------------------------------------------------------------------------------------------
; The busy flag after a write, sampled every 12 clocks.
                move.w  #$3071,d0               ; port 0, $30 (channel 1's operator 1 DT/MUL)
                bsr     ym0_address
                lea     $FF0010,a1
                move.b  #$71,1(a4)
                bsr     samples
                bsr     not_busy
                move.b  #$30,2(a4)              ; port 1, $30 (channel 4's)
                bsr     not_busy
                lea     $FF0030,a1
                move.b  #$71,3(a4)
                bsr     samples
                bsr     not_busy
                lea     $FF0050,a1
                move.b  #$30,(a4)               ; an address write only
                bsr     samples
                bsr     not_busy
                lea     $FF0100,a1
                move.b  #$71,1(a4)
                nop
                bsr     samples
                bsr     not_busy
                lea     $FF0120,a1
                move.b  #$71,1(a4)
                nop
                nop
                bsr     samples
                bsr     not_busy
                lea     $FF0140,a1
                move.b  #$71,1(a4)
                nop
                nop
                nop
                bsr     samples

; The status at each of the four addresses: busy, then with the timers' flags up.
                bsr     not_busy
                move.b  #$71,1(a4)
                lea     $FF0070,a1
                move.b  (a4),(a1)+
                move.b  1(a4),(a1)+
                move.b  2(a4),(a1)+
                move.b  3(a4),(a1)+
                move.w  #$24FF,d0               ; timer A 1023, B 255: an overflow each soon
                bsr     ym0
                move.w  #$2503,d0
                bsr     ym0
                move.w  #$26FF,d0
                bsr     ym0
                move.w  #$270F,d0               ; both loaded and enabled
                bsr     ym0
.flags:         move.b  (a4),d0
                andi.b  #3,d0
                cmp.b   #3,d0
                bne.s   .flags
                bsr     not_busy
                lea     $FF0074,a1
                move.b  (a4),(a1)+
                move.b  1(a4),(a1)+
                move.b  2(a4),(a1)+
                move.b  3(a4),(a1)+
                move.w  #$2730,d0
                bsr     ym0

; ---------------------------------------------------------------------------------------------
; Timer A from its load: timer B (16 samples) runs, and its overflow marks a sample's start.
                lea     timer_a_loads(pc),a2
                lea     $FF0080,a3
                moveq   #5-1,d5
.load:          move.w  (a2)+,d2
                move.w  d2,d0                   ; $24: the top 8 bits
                lsr.w   #2,d0
                ori.w   #$2400,d0
                bsr     ym0
                move.w  d2,d0                   ; $25: the low 2
                andi.w  #3,d0
                ori.w   #$2500,d0
                bsr     ym0
                move.w  #$26FF,d0
                bsr     ym0
                move.w  #$272A,d0               ; timer B loaded and enabled, its flag reset
                bsr     ym0
.sync:          btst    #1,(a4)                 ; timer B's overflow
                beq.s   .sync
                moveq   #0,d0
                move.b  #$1F,1(a4)              ; $27: A loaded (and enabled), B as it was
.poll:          addq.w  #1,d0
                btst    #0,(a4)
                beq.s   .poll
                move.w  d0,(a3)+
                bsr     not_busy
                move.w  #$2730,d0
                bsr     ym0
                dbra    d5,.load

; Timer A from one overflow to the next, load 1000.
                move.w  #$24FA,d0
                bsr     ym0
                move.w  #$2500,d0
                bsr     ym0
                move.w  #$2715,d0               ; A loaded and enabled, its flag reset
                bsr     ym0
.first:         btst    #0,(a4)
                beq.s   .first
                bsr     not_busy
                move.b  #$15,1(a4)              ; the flag reset; A runs on
                moveq   #0,d0
.next:          addq.w  #1,d0
                btst    #0,(a4)
                beq.s   .next
                move.w  d0,$FF0090
                bsr     not_busy
                move.w  #$2730,d0
                bsr     ym0

; ---------------------------------------------------------------------------------------------
; Timer B from its load, the load written k samples after one of its overflows.
                lea     timer_b_delays(pc),a2
                lea     $FF00A0,a3
                moveq   #$FF-256,d2             ; $26 = $FF
                moveq   #4-1,d5
.b_load:        bsr     timer_b
                dbra    d5,.b_load
                moveq   #$FE-256,d2             ; $26 = $FE, at once
                lea     timer_b_delays(pc),a2
                bsr     timer_b

; ---------------------------------------------------------------------------------------------
; The Z80's turn: its program into its RAM, a reset, and the bus given back.
                lea     z80_code(pc),a0
                lea     Z80_RAM,a1
                move.w  #z80_end-z80_code-1,d1
.copy:          move.b  (a0)+,(a1)+
                dbra    d1,.copy
                lea     Z80_RAM+$1000,a1
                moveq   #32-1,d1
.clear:         clr.b   (a1)+
                dbra    d1,.clear
                move.w  #$0000,RESET
                moveq   #64,d1
.hold:          dbra    d1,.hold
                move.w  #$0100,RESET
                move.w  #$0000,BUSREQ
.wait_z80:      move.w  #2000-1,d1              ; let it run, then look
.later:         dbra    d1,.later
                move.w  #$0100,BUSREQ
.grant2:        btst    #0,BUSREQ
                bne.s   .grant2
                move.b  Z80_RAM+$101F,d0
                move.w  #$0000,BUSREQ
                cmp.b   #$A5,d0
                bne.s   .wait_z80
                move.w  #$0100,BUSREQ
.grant3:        btst    #0,BUSREQ
                bne.s   .grant3
                lea     Z80_RAM+$1000,a0
                lea     $FF00C0,a1
                moveq   #32-1,d1
.results:       move.b  (a0)+,(a1)+
                dbra    d1,.results
                move.w  #$0000,BUSREQ

                move.w  #$600D,RESULT
.done:          bra.s   .done
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault

; timer_b: d2 = $26's value, (a2)+ = the delay loops after an overflow; the loops to the first
; overflow from the load go to (a3)+.
timer_b:        move.w  d2,d0
                andi.w  #$FF,d0
                ori.w   #$2600,d0
                bsr.s   ym0
                move.w  #$272A,d0               ; B loaded and enabled, its flag reset
                bsr.s   ym0
.sync:          btst    #1,(a4)
                beq.s   .sync
                move.w  (a2)+,d0
.delay:         dbra    d0,.delay
                move.b  #$28,1(a4)              ; $27: B stopped (its load bit 0), its flag reset
                bsr.s   not_busy
                moveq   #0,d0
                move.b  #$2A,1(a4)              ; and loaded again
.poll:          addq.w  #1,d0
                btst    #1,(a4)
                beq.s   .poll
                move.w  d0,(a3)+
                bsr.s   not_busy
                move.w  #$2730,d0
                bra.s   ym0

; samples: 32 status reads to (a1)+, 12 clocks apart.
samples:
                rept    32
                move.b  (a4),(a1)+
                endr
                rts

not_busy:       btst    #7,(a4)
                bne.s   not_busy
                rts

; ym0: d0 = register (high byte) and value (low byte), written to port 0; ym0_address only
; latches the register.
ym0:            bsr.s   ym0_address
                bsr.s   not_busy
                move.b  d0,1(a4)
                rts
ym0_address:    bsr.s   not_busy
                move.w  d0,-(sp)
                move.b  (sp)+,(a4)
                rts

timer_a_loads:  dc.w    1023, 1022, 1020, 1000, 924
; 144 clocks a sample, 10 a delay loop: 0, 4, 8 and 12 samples
timer_b_delays: dc.w    0, 4*144/10, 8*144/10, 12*144/10

; =============================================================================================
; The Z80 program, copied to Z80 address $0000. ZW: a Z80 address as a little-endian word.
; =============================================================================================
ZW              macro
                dc.b    <((\1)-z80_code),>((\1)-z80_code)
                endm

z80_code:       dc.b    $F3                     ;       di
                dc.b    $31,$00,$20             ;       ld sp,$2000
                dc.b    $21,$00,$40             ;       ld hl,$4000     the YM2612
                dc.b    $11,$00,$10             ;       ld de,$1000     the results
                dc.b    $36,$30                 ;       ld (hl),$30     port 0, $30
                dc.b    $3E,$71                 ;       ld a,$71
                dc.b    $32,$01,$40             ;       ld ($4001),a    a data write: busy
                rept    16
                dc.b    $7E                     ;       ld a,(hl)       the status, 18 T-states apart
                dc.b    $12                     ;       ld (de),a
                dc.b    $1C                     ;       inc e
                endr
                dc.b    $CD                     ;       call not_busy
                ZW      z_not_busy
                dc.b    $3E,$71                 ;       ld a,$71
                dc.b    $32,$01,$40             ;       ld ($4001),a    busy again
                dc.b    $3A,$00,$40             ;       ld a,($4000)    the status at each address
                dc.b    $12,$1C                 ;       ld (de),a; inc e
                dc.b    $3A,$01,$40             ;       ld a,($4001)
                dc.b    $12,$1C
                dc.b    $3A,$02,$40             ;       ld a,($4002)
                dc.b    $12,$1C
                dc.b    $3A,$03,$40             ;       ld a,($4003)
                dc.b    $12,$1C
                dc.b    $01,$FA,$24             ;       ld bc,$24FA     timer A 1000
                dc.b    $CD                     ;       call write
                ZW      z_write
                dc.b    $01,$00,$25             ;       ld bc,$2500
                dc.b    $CD                     ;       call write
                ZW      z_write
                dc.b    $01,$30,$27             ;       ld bc,$2730     stopped, flags reset
                dc.b    $CD                     ;       call write
                ZW      z_write
                dc.b    $01,$15,$27             ;       ld bc,$2715     loaded and enabled
                dc.b    $CD                     ;       call write
                ZW      z_write
                dc.b    $01,$00,$00             ;       ld bc,0
z_poll:         dc.b    $03                     ; poll: inc bc
                dc.b    $CB,$46                 ;       bit 0,(hl)
                dc.b    $28,(z_poll-(*+2))&$FF  ;       jr z,poll
                dc.b    $79,$12,$1C             ;       ld a,c; ld (de),a; inc e
                dc.b    $78,$12,$1C             ;       ld a,b; ld (de),a; inc e
                dc.b    $CD                     ;       call not_busy
                ZW      z_not_busy
                dc.b    $3A,$00,$40             ;       ld a,($4000)    the flag up, not busy
                dc.b    $12,$1C
                dc.b    $3A,$01,$40             ;       ld a,($4001)
                dc.b    $12,$1C
                dc.b    $3A,$02,$40             ;       ld a,($4002)
                dc.b    $12,$1C
                dc.b    $3A,$03,$40             ;       ld a,($4003)
                dc.b    $12,$1C
                dc.b    $FD,$21,$1A,$10         ;       ld iy,$101A     the counts
                dc.b    $11,$00,$11             ;       ld de,$1100     the Z80's RAM
                dc.b    $CD                     ;       call z_count
                ZW      z_count
                dc.b    $11,$11,$7F             ;       ld de,$7F11     the PSG
                dc.b    $CD                     ;       call z_count
                ZW      z_count
                dc.b    $01,$30,$27             ;       ld bc,$2730
                dc.b    $CD                     ;       call write
                ZW      z_write
                dc.b    $3E,$A5                 ;       ld a,$A5        done
                dc.b    $32,$1F,$10             ;       ld ($101F),a
z_done:         dc.b    $18,$FE                 ; done: jr done
z_count:        dc.b    $01,$30,$27             ; count: ld bc,$2730   stopped, flags reset
                dc.b    $CD                     ;       call write
                ZW      z_write
                dc.b    $01,$15,$27             ;       ld bc,$2715     loaded and enabled
                dc.b    $CD                     ;       call write
                ZW      z_write
                dc.b    $01,$00,$00             ;       ld bc,0
                dc.b    $3E,$9F                 ;       ld a,$9F        (the PSG's tone 0 silent)
z_count_loop:   dc.b    $03                     ; loop: inc bc
                dc.b    $12                     ;       ld (de),a
                dc.b    $CB,$46                 ;       bit 0,(hl)
                dc.b    $28,(z_count_loop-(*+2))&$FF    ; jr z,loop
                dc.b    $79                     ;       ld a,c
                dc.b    $FD,$77,$00             ;       ld (iy+0),a
                dc.b    $FD,$23                 ;       inc iy
                dc.b    $C9                     ;       ret
z_write:        dc.b    $CD                     ; write: call not_busy  b = register, c = value
                ZW      z_not_busy
                dc.b    $70                     ;       ld (hl),b
                dc.b    $CD                     ;       call not_busy
                ZW      z_not_busy
                dc.b    $79                     ;       ld a,c
                dc.b    $32,$01,$40             ;       ld ($4001),a
                dc.b    $C9                     ;       ret
z_not_busy:     dc.b    $CB,$7E                 ; not_busy: bit 7,(hl)
                dc.b    $20,$FC                 ;       jr nz,not_busy
                dc.b    $C9                     ;       ret
z80_end:
                even
