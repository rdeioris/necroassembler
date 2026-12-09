; The VDP's DMA (crates/necro-vm/tests/genesis_programs.rs): transfers from work RAM to VRAM,
; CRAM and VSRAM, a VRAM fill and a VRAM copy, each read back through the data port. $FF0000
; holds $600D, or the number of the first check that failed.
;
;  1  32 words from RAM to VRAM 1000h read back
;  2  64 words from RAM to CRAM read back (9 bits of colour)
;  3  40 words from RAM to VSRAM read back (10 bits)
;  4  right after a fill's data write the status says DMA busy (bit 1)
;  5  the fill: the data write puts AB55h at 2000h and moves the address to 2001h; the fill then
;     writes ABh at each address from there with A0 flipped (2000h, 2003h, 2002h, ... 2011h), so
;     2000h-200Fh read ABABh but for the data's 55h, 2010h reads 00ABh and 2012h is untouched
;     (BlastEm 1.0)
;  6  the copy of 16 bytes from VRAM 1000h to 3000h read back

RESULT          equ     $FF0000
SOURCE          equ     $FF0100                 ; 256 words: VRAM's from here, CRAM's from
CRAM_SOURCE     equ     $FF0200                 ; here and VSRAM's from here
VSRAM_SOURCE    equ     $FF0280
VDP_DATA        equ     $C00000
VDP_CTRL        equ     $C00004

                dc.l    $00FFFE00, start
                dcb.l   62, fault               ; vectors 2-63
                .cartridge
                .cartridge_title "NECRO VM VDP DMA"

start:          move.w  #$2700,sr
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                lea     VDP_DATA,a0
                lea     VDP_CTRL,a1
                move.w  #$8004,(a1)             ; reg 0: HINT off
                move.w  #$8114,(a1)             ; reg 1: display off, VINT off, DMA on, V28
                move.w  #$8C81,(a1)             ; reg 12: H40
                move.w  #$8F02,(a1)             ; auto-increment 2

                lea     SOURCE,a3               ; the words the DMAs read
                move.w  #$1020,d0
                move.w  #256-1,d1
.source:        move.w  d0,(a3)+
                add.w   #$0B47,d0
                dbra    d1,.source

                moveq   #1,d7                   ; check 1
                move.w  #$9320,(a1)             ; length 32 words
                move.w  #$9400,(a1)
                move.w  #$9580,(a1)             ; source FF0100h / 2 = 7F8080h
                move.w  #$9680,(a1)
                move.w  #$977F,(a1)
                move.l  #$50000080,(a1)         ; VRAM write at 1000h, DMA: the 68000 waits
                move.l  #$10000000,(a1)         ; VRAM read at 1000h
                lea     SOURCE,a3
                moveq   #32-1,d1
                move.w  #$FFFF,d2
                bsr.w   check

                moveq   #2,d7                   ; check 2
                move.w  #$9340,(a1)             ; length 64 words
                move.w  #$9400,(a1)
                move.w  #$9500,(a1)             ; source FF0200h / 2 = 7F8100h
                move.w  #$9681,(a1)
                move.w  #$977F,(a1)
                move.l  #$C0000080,(a1)         ; CRAM write at 00h, DMA
                move.l  #$00000020,(a1)         ; CRAM read at 00h
                lea     CRAM_SOURCE,a3
                moveq   #64-1,d1
                move.w  #$0EEE,d2
                bsr.w   check

                moveq   #3,d7                   ; check 3
                move.w  #$9328,(a1)             ; length 40 words
                move.w  #$9400,(a1)
                move.w  #$9540,(a1)             ; source FF0280h / 2 = 7F8140h
                move.w  #$9681,(a1)
                move.w  #$977F,(a1)
                move.l  #$40000090,(a1)         ; VSRAM write at 00h, DMA
                move.l  #$00000010,(a1)         ; VSRAM read at 00h
                lea     VSRAM_SOURCE,a3
                moveq   #40-1,d1
                move.w  #$03FF,d2
                bsr.w   check

                moveq   #4,d7                   ; check 4
                move.w  #$8F01,(a1)             ; auto-increment 1
                move.w  #$9310,(a1)             ; length 16 bytes
                move.w  #$9400,(a1)
                move.w  #$9780,(a1)             ; fill
                move.l  #$60000080,(a1)         ; VRAM write at 2000h, DMA
                move.w  #$AB55,(a0)             ; the fill's data
                move.w  (a1),d0
                btst    #1,d0
                beq.w   fail
                bsr.w   wait_dma

                moveq   #5,d7                   ; check 5
                move.w  #$8F02,(a1)
                move.l  #$20000000,(a1)         ; VRAM read at 2000h
                cmp.w   #$AB55,(a0)
                bne.w   fail
                moveq   #7-1,d1
.fill:          cmp.w   #$ABAB,(a0)
                bne.w   fail
                dbra    d1,.fill
                cmp.w   #$00AB,(a0)
                bne.w   fail
                tst.w   (a0)
                bne.w   fail

                moveq   #6,d7                   ; check 6
                move.w  #$8F01,(a1)
                move.w  #$9310,(a1)             ; length 16 bytes
                move.w  #$9400,(a1)
                move.w  #$9500,(a1)             ; from 1000h
                move.w  #$9610,(a1)
                move.w  #$97C0,(a1)             ; copy
                move.l  #$700000C0,(a1)         ; to VRAM 3000h
                bsr.w   wait_dma
                move.w  #$8F02,(a1)
                move.l  #$30000000,(a1)         ; VRAM read at 3000h
                lea     SOURCE,a3
                moveq   #8-1,d1
                move.w  #$FFFF,d2
                bsr.w   check

                move.w  #$600D,RESULT
.done:          bra.s   .done

; Reads d1 + 1 words from the data port and compares each with the next word at a3, both ANDed
; with d2 (a CRAM or VSRAM read's other bits are not driven by the memory).
check:          move.w  (a0),d0
                and.w   d2,d0
                move.w  (a3)+,d3
                and.w   d2,d3
                cmp.w   d3,d0
                bne.w   fail
                dbra    d1,check
                rts

; Waits for the status's DMA bit to clear.
wait_dma:       move.w  (a1),d0
                btst    #1,d0
                bne.s   wait_dma
                rts

fail:           move.w  d7,RESULT
.fail:          bra.s   .fail
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault
