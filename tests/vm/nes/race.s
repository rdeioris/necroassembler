; The $2002 race (tools/vm/compare.py --target nes): $2002 read on each of eight cycles around the
; vertical blank flag rising, with NMIs on. The NESdev wiki's "PPU frame timing": a read one dot
; before the flag rises reads it clear and the flag doesn't rise this frame (no NMI); a read on the
; dot it rises or the next reads it set, clears it, and the NMI doesn't come; a later read reads it
; set and the NMI comes.
;
; After sync (T, whose read started on the dot the flag rose), n = 1, 2 or 3 frames on: NMIs on
; about 180 cycles before the flag rises, the first read at T + 29776 + 29781 (n - 1) + j for j = 0-7, and a second read 12
; cycles later. The flag rises n frames (89342 n dots) after T's dot, so the first read starts
; 3j - 14, 3j - 13 or 3j - 12 dots from it: the three n give every dot from -14 to +9.
;
;   $0300+8(n-1)+j  the first read       $0318+8(n-1)+j  the second read
;   $0330+8(n-1)+j  NMIs taken (0 or 1)
;
;   necro -t nes -o race.nes tests/vm/nes/race.s

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

.org $C000
    .include "common.inc"

FIRST  = RESULTS
SECOND = RESULTS + 24
NMIS   = RESULTS + 48

extra = $02                     ; frames still to wait

.align 256                      ; the timed loop's branches don't cross a page
main:
    LDA #0
    STA sweep
.next:
    JSR sync                    ; T + 9
    BIT PPUSTATUS               ; read at T + 12
    LDX sweep
    LDA J,X
    JSR dfrac                   ; 31 + j
    LDY #23
    JSR wait_y                  ; 29520
    LDX sweep
    LDA FRAMES,X
    STA extra
.frame:
    LDA extra                   ; 29781 a frame: 3 + 2 + 5 + 29768 + 3
    BEQ .last                   ; 3 + 3 at the end
    DEC extra
    JSR wait_frame
    JMP .frame
.last:
    BIT PPUSTATUS               ; the flag cleared (it rose n - 1 frames on, unread)...
    LDA #$80
    STA PPUCTRL                 ; ...and NMIs on, at T + 29598 + 29781 (n - 1) + j
    LDX #31
    JSR wait_x                  ; 166
    NOP
    NOP
    NOP
    LDA PPUSTATUS               ; read at T + 29776 + 29781 (n - 1) + j
    LDY sweep
    STA FIRST,Y
    LDA PPUSTATUS               ; 12 cycles later (more if the NMI came in between)
    STA SECOND,Y
    LDA #0
    STA PPUCTRL
    INC sweep
    LDA sweep
    CMP #24
    BNE .next
    JMP finish

; 29768 cycles with the JSR and the RTS.
wait_frame:
    LDY #23
    JSR wait_y                  ; 29520
    LDX #43
    JSR wait_x                  ; 226
    NOP
    NOP
    NOP
    RTS

nmi:
    PHA
    TXA
    PHA
    LDX sweep
    INC NMIS,X
    PLA
    TAX
    PLA
irq:
    RTI

.align 256
J:
    .db 0, 1, 2, 3, 4, 5, 6, 7
    .db 0, 1, 2, 3, 4, 5, 6, 7
    .db 0, 1, 2, 3, 4, 5, 6, 7
FRAMES:
    .db 0, 0, 0, 0, 0, 0, 0, 0
    .db 1, 1, 1, 1, 1, 1, 1, 1
    .db 2, 2, 2, 2, 2, 2, 2, 2

.goto $FFFA
    .dw nmi, reset, irq

.org $0000 $1FFF
