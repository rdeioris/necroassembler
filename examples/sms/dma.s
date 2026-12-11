; DMA: the Master System has none; this is its closest equivalent, block copies with OUTI.
; Every frame 512 bytes of tile graphics (16 tiles) go from RAM to VRAM during the vertical
; blank with 128 unrolled OUTI instructions, which animates a sliding pattern over the whole
; screen. The program times the copy with the V counter and also times the same copy with OTIR.
;
;   necro -t sms -o dma.sms examples/sms/dma.s

; There is no DMA controller: the VDP's 16 KiB of VRAM are not in the Z80's address space and
; can only be reached one byte at a time through the data port ($BE), so the CPU copies
; everything itself. The fastest ways:
;   OTIR       OUT (C),(HL), HL+1, B-1, repeat while B != 0: 21 cycles a byte, B counts up to 256
;   OUTI       the same once, 16 cycles: unrolled (written out 128 times here) it is 25% faster
; How fast the VDP takes them depends on what it is doing. While it draws the picture it only
; has a free VRAM access slot every so often, and a byte written before the last one is stored
; is lost: during the display, keep data port writes at least 29 cycles apart (OUTI plus a few
; NOPs). In the vertical blank (or with the display off) it has nothing else to do and takes a
; byte every 16 cycles, the fastest the Z80 can send them. So bulk copies happen in the vertical
; blank: 70 lines of 228 cycles on NTSC, 15960 cycles, about 900 bytes with OUTI.

NAMES   = $3800
SAT     = $3F00
TEX     = 64                    ; tiles 64-79: a 4x4-tile (32x32 pixel) texture

; RAM
frames  = $C000                 ; 8 frames of the texture, 512 bytes each: $C000-$CFFF
ticks   = $D000
v_start = $D001
g_tile  = $D002                 ; for generate
g_phase = $D003
lines_outi = $D004
lines_otir = $D005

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
        XOR A
        OUT (VDPCTRL),A
        LD A,CMD_CRAM
        OUT (VDPCTRL),A
        LD HL,palette
        LD BC,32<<8 | VDPDATA
        OTIR

        LD HL,0                 ; the font in colour 15
        CALL vram_write
        LD D,15
        CALL load_font

        ; the name table: the 4x4 texture repeated, entry = TEX + (row & 3) * 4 + (column & 3)
        LD HL,NAMES
        CALL vram_write
        LD D,0
.row:   LD E,0
.col:   LD A,D
        AND 3
        ADD A,A
        ADD A,A
        LD C,A
        LD A,E
        AND 3
        ADD A,C
        ADD A,TEX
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

        LD HL,NAMES + (9*32+1)*2 ; a black panel for the text
        LD C,7
.panel: PUSH HL
        CALL vram_write
        LD B,30
.blank: XOR A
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

        CALL generate           ; the 8 frames of the texture, in RAM

        XOR A
        LD (ticks),A
        IN A,(VDPCTRL)          ; clear the frame interrupt flagged while the display was off:
                                ; with it pending, the interrupt would come at once, mid-picture
        LD A,$E0
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI

        ; once: the first frame of the texture with OTIR, timed
        HALT
        IN A,(VCOUNTER)
        LD (v_start),A
        LD HL,TEX*32
        CALL vram_write
        LD HL,frames
        LD BC,VDPDATA           ; B = 0: 256 bytes
        OTIR
        OTIR                    ; and 256 more
        CALL elapsed
        LD (lines_otir),A

loop:   HALT                    ; the frame interrupt: line 192, the vertical blank begins
        IN A,(VCOUNTER)
        LD (v_start),A

        LD A,(ticks)            ; frame of the texture: a new one every 2 frames
        INC A
        LD (ticks),A
        RRCA
        AND 7
        ADD A,A                 ; * 512: the high byte * 2
        ADD A,>frames
        LD H,A
        LD L,0
        PUSH HL
        LD HL,TEX*32
        CALL vram_write
        POP HL
        LD C,VDPDATA
        CALL copy128            ; 4 x 128 bytes
        CALL copy128
        CALL copy128
        CALL copy128
        CALL elapsed
        LD (lines_outi),A

        LD HL,NAMES + (12*32+22)*2 ; still in the vertical blank: show both times
        CALL vram_write
        LD A,(lines_outi)
        CALL two_digits
        LD HL,NAMES + (13*32+22)*2
        CALL vram_write
        LD A,(lines_otir)
        CALL two_digits
        JR loop

; 128 bytes from HL to the data port (C), 16 cycles each: the "DMA"
copy128:
.repeat 128
        OUTI
.endrepeat
        RET

; A = lines since v_start. The V counter is 8 bits for 262 lines, so on NTSC it counts
; $00-$DA, then jumps back to $D5 and counts on to $FF. A value above $DA is 6 lines later than
; it reads. (Not good for every pair of lines, but for these copies, which start at line 192.)
elapsed:
        IN A,(VCOUNTER)
        CP $DB
        JR C,.before
        ADD A,6
.before:
        LD HL,v_start
        SUB (HL)
        RET

; A = 0-99: two digits, at the current VRAM address
two_digits:
        LD B,'0'-32-1
.tens:  INC B
        SUB 10
        JR NC,.tens
        ADD A,10+'0'-32
        LD C,A
        LD A,B
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        LD A,C
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        RET

; Draws the 8 frames: frame P is a 32x32 pattern of colour ((x + 4P) & 31 XOR y) / 2, so each
; frame slides it 4 pixels. Planar, as the VDP wants it: for each tile (4 per row of tiles), each
; of its 8 rows, 4 bytes holding bit 0, 1, 2 and 3 of the 8 pixels' colours.
generate:
        LD HL,frames
        XOR A
        LD (g_phase),A
.phase: XOR A
        LD (g_tile),A
.tile:  LD A,(g_tile)           ; D = y of the tile's first row = (tile / 4) * 8
        AND $0C
        ADD A,A
        LD D,A
        LD A,(g_tile)           ; E = x of its first column + 4 * phase
        AND 3
        ADD A,A
        ADD A,A
        ADD A,A
        LD E,A
        LD A,(g_phase)
        ADD A,A
        ADD A,A
        ADD A,E
        LD E,A
.trow:  LD C,2                  ; colour bit 0 is bit 1 of x XOR y (the colour is halved)
.plane: PUSH DE
        LD B,8                  ; 8 pixels
.pixel: LD A,E
        AND 31
        XOR D
        AND C
        ADD A,$FF               ; carry = this bit of the colour is set
        RL (HL)                 ; into the byte, from the right
        INC E
        DJNZ .pixel
        INC HL
        POP DE
        SLA C
        BIT 5,C
        JR Z,.plane
        INC D                   ; next row
        LD A,D
        AND 7
        JR NZ,.trow
        LD A,(g_tile)
        INC A
        LD (g_tile),A
        CP 16
        JR NZ,.tile
        LD A,(g_phase)
        INC A
        LD (g_phase),A
        CP 8
        JR NZ,.phase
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
        ; black, then blue, cyan, green, yellow and white
        .db $00, $10, $20, $30, $34, $38, $3C, $2C, $1C, $0C, $0D, $0E, $0F, $1F, $2F, $3F
        .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00

texts:
        .dw NAMES + (10*32+3)*2
        .asciiz "NO DMA: OUTI IN THE VBLANK"
        .dw NAMES + (12*32+1)*2
        .asciiz "512 BYTES WITH OUTI: 00 LINES"
        .dw NAMES + (13*32+1)*2
        .asciiz "512 BYTES WITH OTIR: 00 LINES"
        .dw NAMES + (15*32+4)*2
        .asciiz "OUT OF 70 IN THE VBLANK"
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
