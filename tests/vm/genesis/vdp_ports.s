; The VDP's ports (crates/necro-vm/tests/genesis_programs.rs): registers, VRAM, CRAM and VSRAM
; written and read back through the data port, the pending flag of a two-word command, the vblank
; bit, one VINT and one HINT, and the HV counter. $FF0000 holds $600D, or the number of the first
; check that failed.
;
;  1  VRAM: two words written and read back with auto-increment 2
;  2  auto-increment 1: a word written at an odd address lands on its even word, bytes swapped
;  3  auto-increment 4: every other word, the ones between untouched
;  4  CRAM: two colours written and read back (only the colour bits are compared)
;  5  VSRAM: two words written and read back (only the 10 bits are compared)
;  6  reading the status clears a pending first word: the next control word is a register write
;  7  writing the data port clears it too
;  8  vblank: the status's bit 3 reads 0 in the active display, then 1
;  9  VINT: the level 6 handler runs
; 10  HINT: the level 4 handler runs
; 11  the HV counter read twice in a row on the same line: the H counter moved forward

RESULT          equ     $FF0000
VINTS           equ     $FF0010
HINTS           equ     $FF0012
VDP_DATA        equ     $C00000
VDP_CTRL        equ     $C00004
VDP_HV          equ     $C00008
TIMEOUT         equ     20000

                dc.l    $00FFFE00, start
                dcb.l   26, fault               ; vectors 2-27
                dc.l    hint                    ; 28: level 4 autovector
                dc.l    fault
                dc.l    vint                    ; 30: level 6 autovector
                dcb.l   33, fault               ; vectors 31-63
                .cartridge
                .cartridge_title "NECRO VM VDP PORTS"

start:          move.w  #$2700,sr
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                lea     VDP_DATA,a0
                lea     VDP_CTRL,a1
                move.w  #$8004,(a1)             ; reg 0: HINT off
                move.w  #$8144,(a1)             ; reg 1: display on, VINT off, DMA off, V28
                move.w  #$8C81,(a1)             ; reg 12: H40
                move.w  #$8A00,(a1)             ; reg 10: HINT every line
                clr.w   VINTS
                clr.w   HINTS

                moveq   #1,d7                   ; check 1
                move.w  #$8F02,(a1)             ; auto-increment 2
                move.l  #$40000000,(a1)         ; VRAM write at 0000h
                move.w  #$1234,(a0)
                move.w  #$5678,(a0)
                move.l  #$00000000,(a1)         ; VRAM read at 0000h
                move.w  (a0),d0
                cmp.w   #$1234,d0
                bne.w   fail
                move.w  (a0),d0
                cmp.w   #$5678,d0
                bne.w   fail

                moveq   #2,d7                   ; check 2
                move.w  #$8F01,(a1)             ; auto-increment 1
                move.l  #$40100000,(a1)         ; VRAM write at 0010h
                move.w  #$AABB,(a0)             ; at 0010h
                move.w  #$CCDD,(a0)             ; at 0011h: the word at 0010h, bytes swapped
                move.w  #$8F02,(a1)
                move.l  #$00100000,(a1)         ; VRAM read at 0010h
                move.w  (a0),d0
                cmp.w   #$DDCC,d0
                bne.w   fail

                moveq   #3,d7                   ; check 3
                move.l  #$40200000,(a1)         ; VRAM write at 0020h, auto-increment 2
                move.w  #$9999,(a0)
                move.w  #$9999,(a0)
                move.w  #$9999,(a0)
                move.w  #$8F04,(a1)             ; auto-increment 4
                move.l  #$40200000,(a1)
                move.w  #$1111,(a0)             ; at 0020h
                move.w  #$2222,(a0)             ; at 0024h
                move.w  #$8F02,(a1)
                move.l  #$00200000,(a1)         ; VRAM read at 0020h
                move.w  (a0),d0
                cmp.w   #$1111,d0
                bne.w   fail
                move.w  (a0),d0
                cmp.w   #$9999,d0
                bne.w   fail
                move.w  (a0),d0
                cmp.w   #$2222,d0
                bne.w   fail

                moveq   #4,d7                   ; check 4
                move.l  #$C0000000,(a1)         ; CRAM write at 0
                move.w  #$0E24,(a0)
                move.w  #$FFFF,(a0)
                move.l  #$00000020,(a1)         ; CRAM read at 0
                move.w  (a0),d0
                and.w   #$0EEE,d0
                cmp.w   #$0E24,d0
                bne.w   fail
                move.w  (a0),d0
                and.w   #$0EEE,d0
                cmp.w   #$0EEE,d0
                bne.w   fail

                moveq   #5,d7                   ; check 5
                move.l  #$40000010,(a1)         ; VSRAM write at 0
                move.w  #$0123,(a0)
                move.w  #$02F0,(a0)
                move.l  #$00000010,(a1)         ; VSRAM read at 0
                move.w  (a0),d0
                and.w   #$03FF,d0
                cmp.w   #$0123,d0
                bne.w   fail
                move.w  (a0),d0
                and.w   #$03FF,d0
                cmp.w   #$02F0,d0
                bne.w   fail

                moveq   #6,d7                   ; check 6
                move.l  #$40400000,(a1)         ; VRAM write at 0040h: clear 0040h-0047h
                moveq   #4-1,d1
.clear:         move.w  #0,(a0)
                dbra    d1,.clear
                move.w  #$4000,(a1)             ; a first word, left pending
                move.w  (a1),d0                 ; the status read clears it
                move.w  #$8F04,(a1)             ; so this is a register write: auto-increment 4
                bsr.w   spaced
                bne.w   fail

                moveq   #7,d7                   ; check 7
                move.w  #$8F02,(a1)
                move.l  #$40400000,(a1)         ; clear 0040h-0047h again
                moveq   #4-1,d1
.clear2:        move.w  #0,(a0)
                dbra    d1,.clear2
                move.w  #$4000,(a1)             ; a first word, left pending
                move.w  #0,(a0)                 ; a data write clears it
                move.w  #$8F04,(a1)             ; so this is a register write: auto-increment 4
                bsr.w   spaced
                bne.w   fail

                moveq   #8,d7                   ; check 8
                move.l  #TIMEOUT,d6
.active:        btst    #3,1(a1)                ; status bit 3: vblank
                beq.s   .vblank
                subq.l  #1,d6
                bne.s   .active
                bra.w   fail
.vblank:        btst    #3,1(a1)
                bne.s   .check9
                subq.l  #1,d6
                bne.s   .vblank
                bra.w   fail

.check9:          moveq   #9,d7                   ; check 9
                move.w  #$8164,(a1)             ; reg 1: VINT on
                move.w  #$2000,sr
                move.l  #TIMEOUT,d6
.wait_vint:     tst.w   VINTS
                bne.s   .check10
                subq.l  #1,d6
                bne.s   .wait_vint
                bra.w   fail

.check10:       move.w  #$2700,sr
                move.w  #$8144,(a1)             ; VINT off
                moveq   #10,d7                  ; check 10
                move.w  #$8014,(a1)             ; reg 0: HINT on
                move.w  #$2300,sr
                move.l  #TIMEOUT,d6
.wait_hint:     tst.w   HINTS
                bne.s   .check11
                subq.l  #1,d6
                bne.s   .wait_hint
                bra.w   fail

.check11:       move.w  #$2700,sr
                move.w  #$8004,(a1)             ; HINT off
                moveq   #11,d7                  ; check 11
                lea     VDP_HV,a2
                move.w  #100-1,d6
.read:          move.w  (a2),d0
                move.w  (a2),d1
                move.w  d0,d2
                eor.w   d1,d2
                and.w   #$FF00,d2               ; another line: try again
                bne.s   .again
                cmp.b   d0,d1
                bhi.s   .pass                   ; the H counter moved forward
.again:         dbra    d6,.read
                bra.w   fail

.pass:          move.w  #$600D,RESULT
.done:          bra.s   .done

; Writes AAAAh and BBBBh at VRAM 0040h, reads 0040h-0045h back with auto-increment 2 and sets Z
; when the two words are 4 bytes apart (auto-increment 4).
spaced:         move.l  #$40400000,(a1)
                move.w  #$AAAA,(a0)
                move.w  #$BBBB,(a0)
                move.w  #$8F02,(a1)
                move.l  #$00400000,(a1)
                move.w  (a0),d0
                cmp.w   #$AAAA,d0
                bne.s   .out
                move.w  (a0),d0
                bne.s   .out
                move.w  (a0),d0
                cmp.w   #$BBBB,d0
.out:           rts

vint:           addq.w  #1,VINTS
                rte
hint:           addq.w  #1,HINTS
                rte

fail:           move.w  d7,RESULT
.fail:          bra.s   .fail
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault
