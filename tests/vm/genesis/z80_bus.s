; The Z80's side of the bus (crates/necro-vm/tests/genesis_programs.rs): the 68000 asks for the
; bus and waits for the grant, fills the Z80's RAM and reads it back, programs the YM2612 and the
; bank register, writes the PSG, releases the Z80 from reset and gives the bus back. $FF0000 holds
; $600D, or the number of the first check that failed.
;
;  1  BUSREQ reads 1 in bit 8 before anything asked for the bus
;  2  asking for the bus: bit 8 still reads 1 while the Z80 is held in reset, and 0 (granted)
;     once the reset is released
;  3  the Z80's RAM: 32 bytes written and read back, and the mirror at $A02000; then JR $ at
;     $0000 parks the Z80 once it runs (the pattern run as code would depend on the reset
;     registers, which MAME, BlastEm and necro-vm leave differently)
;  4  the YM2612: registers written through both ports, then the status's busy bit clears (it
;     reads 0 at once here; BlastEm 1.0 sets it for a while after a write)
;  5  the bank register: nine writes
;  6  the PSG, through the VDP's port at $C00011 (the 68000 must not reach it at $A07F11, the
;     Z80's window on the VDP: a console locks up there)
;  7  holding reset again: the bus stays granted
;  8  returning the bus: bit 8 reads 1 again

RESULT          equ     $FF0000
BUSREQ          equ     $A11100
RESET           equ     $A11200
Z80_RAM         equ     $A00000
YM              equ     $A04000
BANK            equ     $A06000

                dc.l    $00FFFE00, start
                dcb.l   62, fault
                .cartridge
                .cartridge_title "NECRO VM Z80 BUS"

start:          move.w  #$2700,sr
                moveq   #1,d7                   ; check 1
                btst    #0,BUSREQ               ; the high byte's bit 0 is bit 8
                beq.w   fail

                moveq   #2,d7                   ; check 2
                move.w  #$0100,BUSREQ
                btst    #0,BUSREQ               ; the Z80 is in reset: not granted
                beq.w   fail
                move.w  #$0100,RESET            ; released: the Z80 stops for the request at its first fetch
.wait:          btst    #0,BUSREQ
                bne.s   .wait

                moveq   #3,d7                   ; check 3
                lea     Z80_RAM,a0
                moveq   #32-1,d1
                moveq   #$11,d0
.fill:          move.b  d0,(a0)+
                add.b   #$07,d0
                dbra    d1,.fill
                lea     Z80_RAM,a0
                moveq   #32-1,d1
                moveq   #$11,d0
.check:         cmp.b   (a0)+,d0
                bne.w   fail
                add.b   #$07,d0
                dbra    d1,.check
                move.b  $A02005,d0              ; the mirror
                cmp.b   $A00005,d0
                bne.w   fail
                cmp.b   #$11+5*7,d0
                bne.w   fail
                move.b  #$18,Z80_RAM            ; JR $ at $0000, for the Z80 to run once it has
                move.b  #$FE,Z80_RAM+1          ; the bus back (the pattern isn't a program)

                moveq   #4,d7                   ; check 4
                move.b  #$28,YM                 ; port 0: key on/off
                move.b  #$F0,YM+1
                move.b  #$B4,YM+2               ; port 1: panning of channel 4
                move.b  #$C0,YM+3
                move.b  #$44,YM                 ; port 0: TL of channel 1's operator 3
                move.b  #$20,YM+1
                move.w  #1000,d1                ; the status's busy bit clears in a few clocks
.busy:          btst    #7,YM
                beq.s   .ready
                dbra    d1,.busy
                bra.w   fail
.ready:

                moveq   #5,d7                   ; check 5: bank 1F8h = FC0000h, lowest bit first
                moveq   #9-1,d1
                move.w  #$1F8,d0
.bank:          move.b  d0,BANK
                lsr.w   #1,d0
                dbra    d1,.bank

                moveq   #6,d7                   ; check 6
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP and its PSG
                move.b  #$9F,$C00011            ; tone 0 volume off
                move.b  #$BF,$C00011            ; tone 1 volume off
                move.b  #$8C,$C00011            ; tone 0 period 1ACh
                move.b  #$1A,$C00011

                moveq   #7,d7                   ; check 7
                move.w  #$0000,RESET            ; held in reset again
                btst    #0,BUSREQ
                bne.w   fail
                move.w  #$0100,RESET

                moveq   #8,d7                   ; check 8
                btst    #0,BUSREQ               ; granted again
                bne.w   fail
                move.w  #$0000,BUSREQ
                btst    #0,BUSREQ
                beq.w   fail

                move.w  #$600D,RESULT
.done:          bra.s   .done
fail:           move.w  d7,RESULT
.fail:          bra.s   .fail
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault
