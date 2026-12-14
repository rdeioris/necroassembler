; The Z80's bank window and the 68000's bus (crates/necro-vm/tests/genesis_programs.rs): for
; each check the Z80 runs a loop of one memory access while the 68000 runs a loop of its own, both
; for the same 48 lines (from the start of a line to the V counter's 48th step after it); each
; counts its times round. The Z80's loop (hand-assembled bytes below, the Z80 mnemonics in the
; comments) is
;
;       LD A,(nn) or LD (nn),A  13 T-states, and what the access waits
;       INC HL                   6
;       LD ($1000),HL           16
;       JR loop                 12
;
; with the access written into it by the 68000 for each check. The 68000's loop is `addq.w #1,d0;
; cmp.b (a2),d4; bne.s` (22 clocks, nearly all of them bus cycles: "busy"), or the same with a
; `mulu.w d3,d3` of 38 clocks with no bus cycle but its fetch ("quiet", 60 clocks). The Z80 is
; released from reset at the start of the first line and stopped with the bus request at the
; end. $FF0010 holds the counts, the Z80's then the 68000's (words), check by check:
;
;  1  Z80 RAM ($1100), the 68000 busy: the Z80's own speed and the 68000's
;  2  ROM through the window ($8100, bank 0: $000100), the 68000 busy
;  3  work RAM read through the window ($F000, bank 1FFh: $FFF000), the 68000 busy
;  4  work RAM written through the window ($F002: $FFF002 gets 5Ah), the 68000 busy
;  5  Z80 RAM, the 68000 quiet
;  6  ROM through the window, the 68000 quiet
;  7  the VDP's HV counter from the Z80's VDP ports ($7F08), the 68000 busy
;  8  the VDP's HV counter through the window ($8008, bank 180h: $C00008), the 68000 busy
;
; $FF0000 holds $600D, or the number of the first check that failed (a count of 0, or a line
; that never came).

RESULT          equ     $FF0000
COUNTS          equ     $FF0010
BUSREQ          equ     $A11100
RESET           equ     $A11200
Z80_RAM         equ     $A00000
Z80_ACCESS      equ     Z80_RAM+6               ; the loop's access instruction
Z80_COUNT       equ     Z80_RAM+$1000           ; the Z80's count (little-endian)
BANK            equ     $A06000
VDP_CTRL        equ     $C00004
VDP_HV          equ     $C00008
LINES           equ     48
TIMEOUT         equ     200000

                dc.l    $00FFFE00, start
                dcb.l   62, fault
                .cartridge
                .cartridge_title "NECRO VM Z80 BANK"

start:          move.w  #$2700,sr
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                lea     VDP_CTRL,a1
                lea     VDP_HV,a2
                lea     COUNTS,a5
                move.w  #$8004,(a1)             ; reg 0: HINT off
                move.w  #$8104,(a1)             ; reg 1: display off, VINT off, V28
                move.w  #$8C81,(a1)             ; reg 12: H40
                moveq   #0,d3                   ; mulu.w d3,d3: 38 clocks

                bsr.w   grab                    ; the Z80's program
                lea     z80_code(pc),a0
                lea     Z80_RAM,a3
                moveq   #z80_end-z80_code-1,d1
.load:          move.b  (a0)+,(a3)+
                dbra    d1,.load

                moveq   #1,d7                   ; check 1: Z80 RAM, busy
                lea     acc_ram(pc),a0
                move.w  #$000,d5
                bsr.w   busy
                moveq   #2,d7                   ; check 2: ROM, busy
                lea     acc_rom(pc),a0
                bsr.w   busy
                moveq   #3,d7                   ; check 3: work RAM read, busy
                lea     acc_wram_read(pc),a0
                move.w  #$1FF,d5
                bsr.w   busy
                moveq   #4,d7                   ; check 4: work RAM write, busy
                lea     acc_wram_write(pc),a0
                bsr.w   busy
                moveq   #5,d7                   ; check 5: Z80 RAM, quiet
                lea     acc_ram(pc),a0
                move.w  #$000,d5
                bsr.w   quiet
                moveq   #6,d7                   ; check 6: ROM, quiet
                lea     acc_rom(pc),a0
                bsr.w   quiet
                moveq   #7,d7                   ; check 7: the VDP's ports, busy
                lea     acc_vdp(pc),a0
                bsr.w   busy
                moveq   #8,d7                   ; check 8: the VDP through the window, busy
                lea     acc_vdp_window(pc),a0
                move.w  #$180,d5
                bsr.w   busy

                move.w  #$600D,RESULT
.done:          bra.s   .done

; Asks for the Z80's bus with the Z80 out of reset, and waits for the grant.
grab:           move.w  #$0100,BUSREQ
                move.w  #$0100,RESET
.grant:         btst    #0,BUSREQ
                bne.s   .grant
                rts

; Puts the access at a0 (3 bytes) in the Z80's loop, clears its count, sets the bank to d5 and
; leaves the Z80 held in reset with the bus given back.
prepare:        bsr.s   grab
                lea     Z80_ACCESS,a3
                move.b  (a0)+,(a3)+
                move.b  (a0)+,(a3)+
                move.b  (a0)+,(a3)+
                clr.b   Z80_COUNT
                clr.b   Z80_COUNT+1
                move.w  d5,d1                   ; the bank, lowest bit first
                moveq   #9-1,d2
.bank:          move.b  d1,BANK
                lsr.w   #1,d1
                dbra    d2,.bank
                move.w  #$0000,RESET
                move.w  #$0000,BUSREQ
                rts

; A check with the 68000 busy: from the start of a line, the Z80 released and the 68000
; counting, until the V counter has stepped LINES times.
busy:           bsr.s   prepare
                bsr.w   sync
                moveq   #0,d0
                move.w  #$0100,RESET
.count:         addq.w  #1,d0
                cmp.b   (a2),d4
                bne.s   .count
                bra.s   finish

; The same with the 68000 quiet.
quiet:          bsr.s   prepare
                bsr.w   sync
                moveq   #0,d0
                move.w  #$0100,RESET
.count:         addq.w  #1,d0
                mulu.w  d3,d3
                cmp.b   (a2),d4
                bne.s   .count

; Stops the Z80 with the bus request and stores both counts; fails on a count of 0.
finish:         move.w  #$0100,BUSREQ
.grant:         btst    #0,BUSREQ
                bne.s   .grant
                move.b  Z80_COUNT+1,d1
                lsl.w   #8,d1
                move.b  Z80_COUNT,d1
                move.w  d1,(a5)+
                move.w  d0,(a5)+
                tst.w   d1
                beq.s   .bad
                rts
.bad:           addq.l  #4,sp
                bra.w   fail

; Waits for the V counter to move on (in lines 8-143, so that the check ends before vblank);
; returns at the start of a line with d4 = its V counter + LINES.
sync:           move.l  #TIMEOUT,d6
                move.b  (a2),d1
.wait:          move.b  (a2),d2
                cmp.b   #$08,d2
                blo.s   .next
                cmp.b   #$90,d2
                bhs.s   .next
                cmp.b   d2,d1
                bne.s   .moved
.next:          move.b  d2,d1
                subq.l  #1,d6
                bne.s   .wait
                addq.l  #8,sp                   ; out of sync and the check
                bra.w   fail
.moved:         move.b  d2,d4
                add.b   #LINES,d4
                rts

fail:           move.w  d7,RESULT
.fail:          bra.s   .fail
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault

; The accesses the 68000 writes into the Z80's loop.
acc_ram:        dc.b    $3A,$00,$11             ; LD A,($1100)
acc_rom:        dc.b    $3A,$00,$81             ; LD A,($8100)
acc_wram_read:  dc.b    $3A,$00,$F0             ; LD A,($F000)
acc_wram_write: dc.b    $32,$02,$F0             ; LD ($F002),A
acc_vdp:        dc.b    $3A,$08,$7F             ; LD A,($7F08)
acc_vdp_window: dc.b    $3A,$08,$80             ; LD A,($8008)

; =============================================================================================
; The Z80 program, copied to Z80 address $0000 (the address of each line is in its comment).
; =============================================================================================
z80_code:
                dc.b    $F3                     ; $0000 start: DI
                dc.b    $3E,$5A                 ; $0001 LD A,$5A                    what a write stores
                dc.b    $21,$00,$00             ; $0003 LD HL,0                     the count
                dc.b    $3A,$00,$11             ; $0006 loop: LD A,($1100)          the access, written here by the 68000 for each check
                dc.b    $23                     ; $0009 INC HL
                dc.b    $22,$00,$10             ; $000A LD ($1000),HL
                dc.b    $18,$F7                 ; $000D JR loop
z80_end:
                even
