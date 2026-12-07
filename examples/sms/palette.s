; Palette: rainbow stripes that flow without redrawing a tile, and a fade to black and back.
; The stripes are solid tiles in colours 2-15: rotating those 14 entries of the colour RAM makes
; them move. The fade darkens every colour through a table before it is written to CRAM.
;
;   necro -t sms -o palette.sms examples/sms/palette.s

; A Master System colour is one byte, %00BBGGRR: 2 bits per channel, 64 colours. The VDP has 32
; of them in its colour RAM (CRAM), 16 for the background and 16 for sprites; CRAM is written
; through the data port after a control word with code 3 (CMD_CRAM). Like VRAM, CRAM is best
; written in the vertical blank: during the display each write shows as a dot of the colour.

NAMES   = $3800
SAT     = $3F00
SOLID   = 64                    ; tiles: the font is 0-58, then solid colours 2-15

; RAM
colours = $C000                 ; 32 colours before the fade: the cycling happens here
ticks   = $C020
level   = $C021                 ; brightness: 3 = full, 0 = black
script  = $C022                 ; where we are in fade_script (a word)
hold    = $C024                 ; frames left at this level

.org $0 $7FFF
.cartridge

; ---------------------------------------------------------------- vectors
        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $38
        PUSH AF
        IN A,(VDPCTRL)
        POP AF
        EI
        RETI

.goto $66
        RETN

; ---------------------------------------------------------------- main
main:
        CALL vdp_init

        LD HL,palette           ; the colours to RAM, where they will be rotated
        LD DE,colours
        LD BC,32
        LDIR
        XOR A                   ; start black: the first frame fades in from it
        LD (level),A
        LD (ticks),A
        LD HL,fade_script
        LD (script),HL
        LD A,1
        LD (hold),A
        CALL write_cram

        LD HL,0
        CALL vram_write
        LD D,1
        CALL load_font
        LD HL,SOLID*32          ; 14 solid tiles, colours 2 to 15 (see video.s)
        CALL vram_write
        LD C,2
.solid: LD B,8
.srow:  LD A,C
        LD D,4
.plane: RRCA
        LD E,A
        SBC A,A
        OUT (VDPDATA),A
        LD A,E
        DEC D
        JR NZ,.plane
        DJNZ .srow
        INC C
        BIT 4,C
        JR Z,.solid

        ; the name table: tile = (row + column) mod 14, diagonal stripes of every colour
        LD HL,NAMES
        CALL vram_write
        LD D,0                  ; row
.row:   LD E,0                  ; column
        LD A,D                  ; (row + column) mod 14, kept as a running value
.mod:   CP 14
        JR C,.col
        SUB 14
        JR .mod
.col:   LD C,A
        ADD A,SOLID
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        LD A,C
        INC A
        CP 14
        JR C,.next
        XOR A
.next:  INC E
        BIT 5,E
        JR Z,.col
        INC D
        LD A,D
        CP 24
        JR NZ,.row

        LD HL,NAMES + (8*32+2)*2 ; a black panel for the text
        LD C,9
.panel: PUSH HL
        CALL vram_write
        LD B,28
.blank: XOR A                   ; tile 0, the space: colour 0
        OUT (VDPDATA),A
        OUT (VDPDATA),A
        DJNZ .blank
        POP HL
        LD DE,64
        ADD HL,DE
        DEC C
        JR NZ,.panel
        LD HL,texts
        CALL print_texts

        LD A,$E0
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI

loop:   HALT
        CALL write_cram         ; in the vertical blank

        ; cycling: every 4 frames, colours 2-15 move one place along (15 comes back to 2)
        LD HL,ticks
        INC (HL)
        LD A,(HL)
        AND 3
        JR NZ,.fade
        LD A,(colours+15)
        LD HL,colours+14
        LD DE,colours+15
        LD BC,13
        LDDR                    ; 14 <- 13 ... 3 <- 2, from the top down so nothing is lost
        LD (colours+2),A

        ; fading: follow the script, one (level, frames) pair at a time
.fade:  LD HL,hold
        DEC (HL)
        JR NZ,loop
        LD HL,(script)
        LD A,(HL)
        CP $FF                  ; end: back to the start
        JR NZ,.step
        LD HL,fade_script
        LD A,(HL)
.step:  LD (level),A
        INC HL
        LD A,(HL)
        LD (hold),A
        INC HL
        LD (script),HL
        JR loop

; The 32 colours, each one darkened by fade_table for the current level, to CRAM.
write_cram:
        XOR A
        OUT (VDPCTRL),A
        LD A,CMD_CRAM
        OUT (VDPCTRL),A
        LD A,(level)
        RRCA
        RRCA                    ; level * 64: where this level's 64 colours start
        LD C,A
        LD D,>fade_table        ; the table is page-aligned, so E alone indexes it
        LD HL,colours
        LD B,32
.col:   LD A,(HL)
        INC HL
        OR C
        LD E,A
        LD A,(DE)
        OUT (VDPDATA),A
        DJNZ .col
        RET

; ---------------------------------------------------------------- VDP routines

vdp_registers:
        .db $04,CMD_REG|0
        .db $80,CMD_REG|1
        .db $FF,CMD_REG|2
        .db $FF,CMD_REG|3
        .db $FF,CMD_REG|4
        .db $FF,CMD_REG|5
        .db $FB,CMD_REG|6
        .db $00,CMD_REG|7
        .db $00,CMD_REG|8
        .db $00,CMD_REG|9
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

; ---------------------------------------------------------------- data

palette:
        ; 0 black, 1 white, 2-15 a rainbow
        .db $00, $3F, $03, $07, $0B, $0F, $0E, $0C, $1C, $3C, $38, $34, $30, $31, $33, $23
        .db $00, $3F, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00

fade_script:                    ; level, frames to stay there; $FF = start again
        .db 1,8, 2,8, 3,180     ; fade in, then 3 seconds at full brightness
        .db 2,8, 1,8, 0,30      ; fade out, half a second of black
        .db $FF

texts:
        .dw NAMES + (9*32+12)*2
        .asciiz "PALETTE"
        .dw NAMES + (11*32+3)*2
        .asciiz "COLOURS 2-15 ROTATE IN CRAM"
        .dw NAMES + (13*32+5)*2
        .asciiz "THE TILES NEVER CHANGE"
        .dw NAMES + (15*32+3)*2
        .asciiz "FADES: 4 LEVELS A CHANNEL"
        .dw 0

; The fade, computed by the assembler: entries L*64 to L*64+63 hold the 64 colours at level L
; (0-3), each of the three 2-bit channels lowered by 3 - L and stopped at 0. (a > b) is 1 or 0,
; so (a > b) * (a - b) is max(a - b, 0).
.align 256
fade_table:
.repeat 256, i
fc = i & 63                     ; the colour
fk = 3 - (i >> 6)               ; how much darker
        .db ((fc & 3) > fk) * ((fc & 3) - fk) | (((fc >> 2) & 3) > fk) * (((fc >> 2) & 3) - fk) << 2 | (((fc >> 4) & 3) > fk) * (((fc >> 4) & 3) - fk) << 4
.endrepeat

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
