; Stand-in for the Mega Drive's TMSS boot ROM (tmss.md), for BlastEm (tools/vm/compare.py): BlastEm
; emulates a console with TMSS only with that ROM, and only such a console takes the programs'
; write of 'SEGA' to $A14000 (on one without it, the write gets no DTACK and the 68000 hangs).
; Sega's ROM shows its licence screen for about two seconds; this one hands over at once: it
; copies a stub to the top of work RAM, and the stub maps the cartridge in ($A14101 bit 0) and
; jumps through the cartridge's reset vectors, as the console's reset would.
;
; Assemble with `necro -t 68000`.

STUB            equ     $FFFF00

                dc.l    $00FFFE00, start
                dcb.l   62, start

start:          move.w  #$2700,sr
                lea     stub,a0
                lea     STUB,a1
                moveq   #(stub_end-stub)/2-1,d0
.copy:          move.w  (a0)+,(a1)+
                dbra    d0,.copy
                jmp     STUB

stub:           move.b  #1,$A14101              ; the cartridge at 000000h
                move.l  $0,a7                   ; its SSP and PC
                move.l  $4,a0
                jmp     (a0)
stub_end:
