; Scroll: a chequered background gliding sideways and swaying up and down, one pixel at a time.
; The whole 32x28-tile map moves with the VDP's scroll registers: register 8 (X) and register 9
; (Y), written in the vertical blank of every frame.
;
;   necro -t sms -o scroll.sms examples/sms/scroll.s

NAMES   = $3800
SAT     = $3F00
BLUE    = 64                    ; tiles: the font is 0-58, then two bevelled blocks
ORANGE  = 65

scroll_x = $C000                ; RAM
ticks   = $C001
stride  = $C002

.org $0 $7FFF
.cartridge

; ---------------------------------------------------------------- vectors
        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $38                       ; frame interrupt
        PUSH AF
        IN A,(VDPCTRL)          ; acknowledge
        POP AF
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
        LD HL,BLUE*32           ; the two blocks follow each other in VRAM
        CALL vram_write
        LD HL,blocks
        LD B,16
        LD DE,4
        CALL chunky_to_planar

        ; The map is 32x28 tiles (256x224 pixels) and the screen shows 32x24 of it: scrolling
        ; wraps around, so the map is drawn whole, all 28 rows. Squares of 2x2 tiles, alternating.
        LD HL,NAMES
        CALL vram_write
        LD D,0                  ; row
.row:   LD E,0                  ; column
.col:   LD A,D
        XOR E
        AND 2                   ; bit 1 of row ^ column: changes every 2 tiles
        RRCA
        ADD A,BLUE
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        INC E
        BIT 5,E
        JR Z,.col
        INC D
        LD A,D
        CP 28
        JR NZ,.row

        LD HL,NAMES + (10*32+5)*2 ; a dark panel for the text, which scrolls with the map
        LD C,5
.panel: LD B,22
        LD E,0                  ; tile 0: the space
        PUSH HL
        CALL fill
        POP HL
        LD DE,64                ; next row
        ADD HL,DE
        DEC C
        JR NZ,.panel
        LD HL,texts
        CALL print_texts

        XOR A
        LD (scroll_x),A
        LD (ticks),A

        LD A,$E0                ; display and frame interrupt on
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI

loop:   HALT                    ; wait for the vertical blank
        ; X: the background moves right as register 8 grows. 256 values, wrapping by itself
        LD A,(scroll_x)
        INC A
        LD (scroll_x),A
        OUT (VDPCTRL),A
        LD A,CMD_REG|8
        OUT (VDPCTRL),A

        ; Y: the background moves up as register 9 grows. The map is 224 lines high, so the
        ; register wraps at 224, not 256: a negative offset is written as 224 - n. The VDP only
        ; reads register 9 at the start of a frame, so it is written in the vertical blank.
        LD HL,ticks
        INC (HL)
        LD A,(HL)
        RRCA                    ; one step of the sine every 2 frames
        AND 63
        LD E,A
        LD D,0
        LD HL,sine
        ADD HL,DE
        LD A,(HL)               ; -40..40
        OR A
        JP P,.pos
        ADD A,224
.pos:   OUT (VDPCTRL),A
        LD A,CMD_REG|9
        OUT (VDPCTRL),A
        JR loop

; ---------------------------------------------------------------- VDP routines

vdp_registers:
        .db $24,CMD_REG|0       ; mode 4; bit 5 hides the leftmost 8 pixels, where the column
                                ; that is scrolling in would show (bit 6 would keep lines 0-15
                                ; still horizontally, bit 7 columns 24-31 vertically: status bars)
        .db $80,CMD_REG|1
        .db $FF,CMD_REG|2
        .db $FF,CMD_REG|3
        .db $FF,CMD_REG|4
        .db $FF,CMD_REG|5
        .db $FB,CMD_REG|6
        .db $00,CMD_REG|7       ; border colour: sprite colour 0, the same dark blue
        .db $00,CMD_REG|8       ; X scroll
        .db $00,CMD_REG|9       ; Y scroll
        .db $FF,CMD_REG|10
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

; HL = VRAM address, B = count, E = tile
fill:
        CALL vram_write
.loop:  LD A,E
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        DJNZ .loop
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
        ; 0 dark blue, 1 white, 2-4 blue block (light, face, shadow), 5-7 orange block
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

sine:   ; 64 steps, +-40 lines
        .db 0, 4, 8, 12, 15, 19, 22, 25, 28, 31, 33, 35, 37, 38, 39, 40
        .db 40, 40, 39, 38, 37, 35, 33, 31, 28, 25, 22, 19, 15, 12, 8, 4
        .db 0, -4, -8, -12, -15, -19, -22, -25, -28, -31, -33, -35, -37, -38, -39, -40
        .db -40, -40, -39, -38, -37, -35, -33, -31, -28, -25, -22, -19, -15, -12, -8, -4

texts:
        .dw NAMES + (11*32+8)*2
        .asciiz "SMOOTH SCROLLING"
        .dw NAMES + (13*32+7)*2
        .asciiz "REGISTER 8: X 0-255"
        .dw NAMES + (14*32+7)*2
        .asciiz "REGISTER 9: Y 0-223"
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
