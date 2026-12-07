; Raster: a still title, a band that waves like a flag and four stripes scrolling at different
; speeds, all on one background. Register 10 = 0 makes the VDP raise a line interrupt at the end of
; every line, and its handler writes the next line's X scroll (register 8) from a table of 192
; values that the main program rebuilds in each vertical blank.
;
;   necro -t sms -o raster.sms examples/sms/raster.s

NAMES   = $3800
SAT     = $3F00
BLUE    = 64                    ; tiles: the font is 0-58, then two bevelled blocks
ORANGE  = 65

; RAM
lines   = $C100                 ; 256 bytes (page-aligned, so INC L steps through it): the X
                                ; scroll of each line
ticks   = $C000
vblank  = $C001                 ; set by the frame interrupt
stride  = $C002

.org $0 $7FFF
.cartridge

; ---------------------------------------------------------------- vectors
        DI
        IM 1
        LD SP,$DFF0
        JP main

; One interrupt per line: 228 CPU cycles per line, and this handler takes about 110 with the
; interrupt's own 13. To be that quick it keeps its registers in the alternate set, which the
; main program leaves alone: HL' points into the table, C' = the control port, B' = CMD_REG|8.
; No PUSH, no POP: EXX and EX AF,AF' swap everything in 8 cycles.
.goto $38
        EX AF,AF'
        EXX
        IN A,(VDPCTRL)          ; acknowledge; bit 7 = frame interrupt
        OR A
        JP M,frame
        LD A,(HL)               ; the next line's scroll
        INC L
        OUT (C),A               ; register write: the value...
        OUT (C),B               ; ...then $80 | 8
        EXX
        EX AF,AF'
        EI
        RETI

; The frame interrupt, at line 192: rewind to the start of the table. The line counter is
; reloaded from register 10 during the vertical blank, so the first line interrupt comes at the
; end of line 0 again.
frame:  LD HL,lines
        LD A,(HL)               ; line 0's scroll
        INC L
        OUT (C),A
        OUT (C),B
        LD A,1
        LD (vblank),A
        EXX
        EX AF,AF'
        EI
        RETI

.goto $66
        RETN

; ---------------------------------------------------------------- main
main:
        CALL vdp_init
        XOR A
        OUT (VDPCTRL),A
        LD A,CMD_CRAM
        OUT (VDPCTRL),A
        LD HL,palette
        LD BC,32<<8 | VDPDATA
        OTIR

        LD HL,0
        CALL vram_write
        LD D,1
        CALL load_font
        LD HL,BLUE*32
        CALL vram_write
        LD HL,blocks
        LD B,16
        LD DE,4
        CALL chunky_to_planar

        ; the map: rows 6-15 a chequer of 2x2-tile squares, rows 16-23 vertical stripes (each
        ; pair of rows shifted by one column); rows 0-5 stay blank for the title
        LD HL,NAMES + (6*32)*2
        CALL vram_write
        LD D,6                  ; row
.row:   LD E,0                  ; column
.col:   LD A,D
        CP 16
        LD A,E
        JR C,.chequer
        SRL A                   ; stripes: (column / 2 + row / 2) & 1
        LD C,A
        LD A,D
        SRL A
        ADD A,C
        JR .tile
.chequer:
        XOR D                   ; chequer: bit 1 of row ^ column
        RRCA
.tile:  AND 1
        ADD A,BLUE
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        INC E
        BIT 5,E
        JR Z,.col
        INC D
        LD A,D
        CP 24
        JR NZ,.row

        LD HL,texts
        CALL print_texts

        LD HL,lines             ; all lines at 0 to start with
        LD B,0
.clr:   LD (HL),0
        INC HL
        DJNZ .clr
        XOR A
        LD (ticks),A
        LD (vblank),A

        EXX                     ; the handler's registers
        LD HL,lines
        LD BC,(CMD_REG|8)<<8 | VDPCTRL
        EXX

        LD A,$E0                ; display and frame interrupt on
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI
        ; From here on the main program must not touch the VDP: an interrupt between the two
        ; bytes of its command would mix them up with the handler's.

loop:   HALT                    ; woken by every line: wait for the frame interrupt's flag
        LD A,(vblank)
        OR A
        JR Z,loop
        XOR A
        LD (vblank),A

        ; We are in the vertical blank: about 70 lines before line 0 is drawn and the handler
        ; starts reading the table again. Rebuilding it takes about 25.
        LD HL,ticks
        INC (HL)

        ; lines 48-127, the wave: a sine along the lines, moving with time
        LD HL,lines+48
        LD A,(ticks)
        LD C,A                  ; C = phase
        LD B,80
.wave:  LD A,C
        AND 63
        LD E,A
        LD D,0
        PUSH HL
        LD HL,sine
        ADD HL,DE
        LD A,(HL)
        POP HL
        LD (HL),A
        INC L
        INC C
        INC C                   ; 2 steps per line: a full wave every 32 lines
        DJNZ .wave

        ; lines 128-191, four bands of 16 lines at -1, -2, -3, -4 pixels per frame
        LD A,(ticks)
        NEG
        LD D,A                  ; the slowest band's step
        LD E,A                  ; scroll of the current band
        LD C,4
.band:  LD B,16
.bline: LD (HL),E
        INC L
        DJNZ .bline
        LD A,E
        ADD A,D
        LD E,A
        DEC C
        JR NZ,.band
        JR loop

; ---------------------------------------------------------------- VDP routines

vdp_registers:
        .db $34,CMD_REG|0       ; mode 4, line interrupt on (bit 4), left column hidden (bit 5)
        .db $80,CMD_REG|1
        .db $FF,CMD_REG|2
        .db $FF,CMD_REG|3
        .db $FF,CMD_REG|4
        .db $FF,CMD_REG|5
        .db $FB,CMD_REG|6
        .db $00,CMD_REG|7
        .db $00,CMD_REG|8
        .db $00,CMD_REG|9
        .db $00,CMD_REG|10      ; line counter: 0 = an interrupt after every line
vdp_registers_end:

vdp_init:
        IN A,(VDPCTRL)
        LD HL,vdp_registers
        LD BC,(vdp_registers_end-vdp_registers)<<8 | VDPCTRL
        OTIR
        LD HL,0
        CALL vram_write
        LD BC,$4000
.clear: XOR A
        OUT (VDPDATA),A
        DEC BC
        LD A,B
        OR C
        JR NZ,.clear
        LD HL,SAT
        CALL vram_write
        LD A,$D0
        OUT (VDPDATA),A
        RET

vram_write:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OR CMD_VRAM
        OUT (VDPCTRL),A
        RET

print_texts:
.next:  LD E,(HL)
        INC HL
        LD D,(HL)
        INC HL
        LD A,D
        OR E
        RET Z
        EX DE,HL
        CALL vram_write
        EX DE,HL
.char:  LD A,(HL)
        INC HL
        OR A
        JR Z,.next
        SUB 32
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        JR .char

load_font:
        LD HL,font
        LD BC,59*8
.row:   PUSH BC
        LD E,(HL)
        INC HL
        LD C,D
        LD B,4
.plane: XOR A
        RRC C
        JR NC,.zero
        LD A,E
.zero:  OUT (VDPDATA),A
        DJNZ .plane
        POP BC
        DEC BC
        LD A,B
        OR C
        JR NZ,.row
        RET

; One hex digit per pixel to planar rows (see video.s). HL = source, B = rows, DE = row stride.
chunky_to_planar:
        LD (stride),DE
.row:   PUSH BC
        LD C,1
.plane: PUSH HL
        LD B,4
.pair:  LD A,(HL)
        INC HL
        LD D,A
        LD A,C
        RLCA
        RLCA
        RLCA
        RLCA
        AND D
        ADD A,$FF
        RL E
        LD A,D
        AND C
        ADD A,$FF
        RL E
        DJNZ .pair
        LD A,E
        OUT (VDPDATA),A
        POP HL
        SLA C
        BIT 4,C
        JR Z,.plane
        LD DE,(stride)
        ADD HL,DE
        POP BC
        DJNZ .row
        RET

; ---------------------------------------------------------------- data

palette:
        .db $10, $3F, $3E, $38, $20, $1F, $0B, $06, $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00

blocks:
        .db $22, $22, $22, $23  ; blue
        .db $23, $33, $33, $34
        .db $23, $33, $33, $34
        .db $23, $33, $33, $34
        .db $23, $33, $33, $34
        .db $23, $33, $33, $34
        .db $23, $33, $33, $34
        .db $34, $44, $44, $44
        .db $55, $55, $55, $56  ; orange
        .db $56, $66, $66, $67
        .db $56, $66, $66, $67
        .db $56, $66, $66, $67
        .db $56, $66, $66, $67
        .db $56, $66, $66, $67
        .db $56, $66, $66, $67
        .db $67, $77, $77, $77

sine:   ; 64 steps, +-12 pixels
        .db 0, 1, 2, 3, 5, 6, 7, 8, 8, 9, 10, 11, 11, 11, 12, 12
        .db 12, 12, 12, 11, 11, 11, 10, 9, 8, 8, 7, 6, 5, 3, 2, 1
        .db 0, -1, -2, -3, -5, -6, -7, -8, -8, -9, -10, -11, -11, -11, -12, -12
        .db -12, -12, -12, -11, -11, -11, -10, -9, -8, -8, -7, -6, -5, -3, -2, -1

texts:
        .dw NAMES + (1*32+4)*2
        .asciiz "RASTER: LINE INTERRUPTS"
        .dw NAMES + (3*32+2)*2
        .asciiz "REGISTER 8 REWRITTEN AFTER"
        .dw NAMES + (4*32+2)*2
        .asciiz "EACH LINE, FROM A TABLE"
        .dw 0

; our own 5x7 font in 8x8 cells, ASCII 32 to 90
font:
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $10, $10, $10, $10, $00, $10, $00
        .db $28, $28, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $10, $20, $00, $00, $00, $00, $00
        .db $08, $10, $20, $20, $20, $10, $08, $00
        .db $20, $10, $08, $08, $08, $10, $20, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $10, $10, $7C, $10, $10, $00, $00
        .db $00, $00, $00, $00, $30, $10, $20, $00
        .db $00, $00, $00, $7C, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $30, $30, $00
        .db $00, $04, $08, $10, $20, $40, $00, $00
        .db $38, $44, $4C, $54, $64, $44, $38, $00
        .db $10, $30, $10, $10, $10, $10, $38, $00
        .db $38, $44, $04, $08, $10, $20, $7C, $00
        .db $7C, $08, $10, $08, $04, $44, $38, $00
        .db $08, $18, $28, $48, $7C, $08, $08, $00
        .db $7C, $40, $78, $04, $04, $44, $38, $00
        .db $18, $20, $40, $78, $44, $44, $38, $00
        .db $7C, $04, $08, $10, $20, $20, $20, $00
        .db $38, $44, $44, $38, $44, $44, $38, $00
        .db $38, $44, $44, $3C, $04, $08, $30, $00
        .db $00, $30, $30, $00, $30, $30, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $7C, $00, $7C, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $38, $44, $04, $08, $10, $00, $10, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $38, $44, $44, $7C, $44, $44, $44, $00
        .db $78, $44, $44, $78, $44, $44, $78, $00
        .db $38, $44, $40, $40, $40, $44, $38, $00
        .db $78, $44, $44, $44, $44, $44, $78, $00
        .db $7C, $40, $40, $78, $40, $40, $7C, $00
        .db $7C, $40, $40, $78, $40, $40, $40, $00
        .db $38, $44, $40, $5C, $44, $44, $3C, $00
        .db $44, $44, $44, $7C, $44, $44, $44, $00
        .db $38, $10, $10, $10, $10, $10, $38, $00
        .db $1C, $08, $08, $08, $08, $48, $30, $00
        .db $44, $48, $50, $60, $50, $48, $44, $00
        .db $40, $40, $40, $40, $40, $40, $7C, $00
        .db $44, $6C, $54, $54, $44, $44, $44, $00
        .db $44, $44, $64, $54, $4C, $44, $44, $00
        .db $38, $44, $44, $44, $44, $44, $38, $00
        .db $78, $44, $44, $78, $40, $40, $40, $00
        .db $38, $44, $44, $44, $54, $48, $34, $00
        .db $78, $44, $44, $78, $50, $48, $44, $00
        .db $3C, $40, $40, $38, $04, $04, $78, $00
        .db $7C, $10, $10, $10, $10, $10, $10, $00
        .db $44, $44, $44, $44, $44, $44, $38, $00
        .db $44, $44, $44, $44, $44, $28, $10, $00
        .db $44, $44, $44, $54, $54, $54, $28, $00
        .db $44, $44, $28, $10, $28, $44, $44, $00
        .db $44, $44, $28, $10, $10, $10, $10, $00
        .db $7C, $04, $08, $10, $20, $40, $7C, $00
