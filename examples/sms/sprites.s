; Sprites: four ghosts floating across the screen, animated over four frames.
; Each 16x16 ghost is two hardware sprites in 8x16 mode (register 1 bit 1). The program keeps a
; copy of the sprite attribute table in RAM, moves the ghosts there during the frame and copies
; it to VRAM at the start of each vertical blank, when the frame interrupt wakes it up.
;
;   necro -t sms -o sprites.sms examples/sms/sprites.s

NAMES   = $3800                 ; name table
SAT     = $3F00                 ; sprite attribute table: 64 Y bytes, then at $3F80 X,tile pairs
BRICK   = 60                    ; tiles: the font is 0-58, then the brick
GHOST   = 64                    ; 4 frames of 4 tiles (left top, left bottom, right top, right bottom)

; RAM
ticks   = $C000                 ; frames since the start
stride  = $C002                 ; a word for chunky_to_planar
ghosts  = $C010                 ; 4 ghosts of 4 bytes:
G_Y     = 0                     ;   base line
G_SPEED = 1                     ;   pixels per frame
G_PHASE = 2                     ;   where it is in the bobbing and the animation
G_X     = 3                     ;   X position
sat_y   = $C020                 ; the RAM copy of the table: 8 Y values and the $D0 end marker
sat_xn  = $C030                 ;   and 8 X, tile pairs

.org $0 $7FFF
.cartridge

; ---------------------------------------------------------------- vectors
        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $38                       ; frame interrupt (IM 1)
        PUSH AF
        IN A,(VDPCTRL)          ; reading the status acknowledges the interrupt
        POP AF
        EI
        RETI

.goto $66                       ; Pause
        RETN

; ---------------------------------------------------------------- main
main:
        CALL vdp_init

        XOR A                   ; the palettes
        OUT (VDPCTRL),A
        LD A,CMD_CRAM
        OUT (VDPCTRL),A
        LD HL,palette
        LD BC,32<<8 | VDPDATA
        OTIR

        LD HL,0                 ; the font, colour 1
        CALL vram_write
        LD D,1
        CALL load_font

        LD HL,BRICK*32          ; the brick
        CALL vram_write
        LD HL,brick
        LD B,8
        LD DE,4
        CALL chunky_to_planar

        ; the ghosts. In 8x16 mode a sprite shows tile N (made even) above tile N+1, so each
        ; frame is stored as the left column (rows 0-15) then the right column
        LD HL,GHOST*32
        CALL vram_write
        LD HL,ghost0
        LD B,4
.frame: PUSH BC
        PUSH HL
        LD B,16                 ; 16 rows of the left half...
        LD DE,8                 ; ...in a source 8 bytes (16 pixels) wide
        CALL chunky_to_planar
        POP HL
        PUSH HL
        LD DE,4                 ; the right half starts 8 pixels in
        ADD HL,DE
        LD B,16
        LD DE,8
        CALL chunky_to_planar
        POP HL
        LD DE,16*8              ; the next frame
        ADD HL,DE
        POP BC
        DJNZ .frame

        LD HL,texts
        CALL print_texts
        LD HL,NAMES + (20*32)*2 ; the ground: 4 rows of bricks
        LD B,4*32
        LD E,BRICK
        CALL fill

        LD HL,ghost_start       ; the ghosts' starting state
        LD DE,ghosts
        LD BC,16
        LDIR
        XOR A
        LD (ticks),A
        CALL update_ghosts

        IN A,(VDPCTRL)          ; clear the frame interrupt flagged while the display was off:
                                ; with it pending, the interrupt would come at once, mid-picture
        ; display on, frame interrupt on, 8x16 sprites: register 1 = %11100010
        LD A,$E2
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI

loop:   HALT                    ; sleep until the frame interrupt: the vertical blank begins
        CALL upload_sat         ; first the VRAM writes, while the VDP is not drawing
        CALL update_ghosts      ; then the next frame's positions, in RAM
        JR loop

; Copies the RAM table to the VDP: in the vertical blank OTIR's 21 cycles a byte are safe.
upload_sat:
        LD HL,SAT
        CALL vram_write
        LD HL,sat_y
        LD BC,9<<8 | VDPDATA    ; 8 Y values and the end marker
        OTIR
        LD HL,SAT+$80
        CALL vram_write
        LD HL,sat_xn
        LD BC,16<<8 | VDPDATA
        OTIR
        RET

; Moves the ghosts and fills sat_y / sat_xn: two sprites per ghost, 8 pixels apart.
update_ghosts:
        LD HL,ticks
        INC (HL)
        LD IX,ghosts
        LD HL,sat_y
        LD DE,sat_xn
        LD B,4
.ghost: LD A,(IX+G_X)           ; move right; X wraps at 256 by itself
        ADD A,(IX+G_SPEED)
        LD (IX+G_X),A

        PUSH HL                 ; Y = base + a sine bob of +-3 lines
        LD A,(ticks)
        ADD A,(IX+G_PHASE)
        AND 31
        LD HL,bob
        ADD A,L
        LD L,A
        JR NC,.nc
        INC H
.nc:    LD A,(HL)
        ADD A,(IX+G_Y)
        POP HL
        LD (HL),A               ; both sprites on the same line (the VDP draws from Y+1)
        INC HL
        LD (HL),A
        INC HL

        LD A,(ticks)            ; frame of animation = bits 3-4 of ticks: a new one every 8
        RRCA                    ; frames, each ghost out of step with the others
        RRCA
        RRCA
        ADD A,(IX+G_PHASE)
        AND 3
        ADD A,A
        ADD A,A                 ; 4 tiles a frame
        ADD A,GHOST
        LD C,A

        LD A,(IX+G_X)           ; left sprite: X, tile
        LD (DE),A
        INC DE
        LD A,C
        LD (DE),A
        INC DE
        LD A,(IX+G_X)           ; right sprite: X + 8, tile + 2
        ADD A,8
        LD (DE),A
        INC DE
        LD A,C
        ADD A,2
        LD (DE),A
        INC DE

        INC IX
        INC IX
        INC IX
        INC IX
        DJNZ .ghost
        LD (HL),$D0             ; a Y of $D0 ends the list: the VDP ignores sprites 8-63
        RET

; ---------------------------------------------------------------- VDP routines

vdp_registers:
        .db $24,CMD_REG|0       ; mode 4, left column hidden (sprites half off the left edge)
        .db $80,CMD_REG|1       ; display off while we load
        .db $FF,CMD_REG|2       ; name table at $3800
        .db $FF,CMD_REG|3
        .db $FF,CMD_REG|4
        .db $FF,CMD_REG|5       ; sprite attribute table at $3F00
        .db $FB,CMD_REG|6       ; sprite tiles from $0000: the same tiles as the background
        .db $00,CMD_REG|7       ; border: sprite colour 0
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
        ; background: night blue, white, mortar, brick, light brick
        .db $10, $3F, $15, $06, $0B, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00
        ; sprites: 0 transparent (and the border), 1 eye white, 2 pupil blue, 3 ghost red
        .db $10, $3F, $30, $03, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00

ghost_start:                    ; base line, speed, phase, X
        .db 56, 1, 0, 0
        .db 84, 2, 9, 70
        .db 112, 1, 18, 150
        .db 136, 2, 27, 30

bob:    ; 32 steps of a sine, +-3
        .db 0, 1, 1, 2, 2, 2, 3, 3, 3, 3, 3, 2, 2, 2, 1, 1
        .db 0, -1, -1, -2, -2, -2, -3, -3, -3, -3, -3, -2, -2, -2, -1, -1

brick:
        .db $33, $33, $33, $32
        .db $44, $43, $33, $32
        .db $33, $33, $33, $32
        .db $22, $22, $22, $22
        .db $33, $32, $33, $33
        .db $33, $32, $44, $43
        .db $33, $32, $33, $33
        .db $22, $22, $22, $22

; four frames: the skirt's wave moves one pixel along in each
ghost0:
        .db $00, $00, $03, $33, $33, $30, $00, $00    ; .....333333.....
        .db $00, $03, $33, $33, $33, $33, $30, $00    ; ...3333333333...
        .db $00, $33, $33, $33, $33, $33, $33, $00    ; ..333333333333..
        .db $03, $31, $11, $13, $31, $11, $13, $30    ; .33111133111133.
        .db $03, $31, $12, $23, $31, $12, $23, $30    ; .33112233112233.
        .db $33, $31, $12, $23, $31, $12, $23, $33    ; 3331122331122333
        .db $33, $31, $11, $13, $31, $11, $13, $33    ; 3331111331111333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $30, $33, $30, $33, $30, $33, $30    ; 333.333.333.333.
        .db $33, $00, $33, $00, $33, $00, $33, $00    ; 33..33..33..33..
ghost1:
        .db $00, $00, $03, $33, $33, $30, $00, $00    ; .....333333.....
        .db $00, $03, $33, $33, $33, $33, $30, $00    ; ...3333333333...
        .db $00, $33, $33, $33, $33, $33, $33, $00    ; ..333333333333..
        .db $03, $31, $11, $13, $31, $11, $13, $30    ; .33111133111133.
        .db $03, $31, $12, $23, $31, $12, $23, $30    ; .33112233112233.
        .db $33, $31, $12, $23, $31, $12, $23, $33    ; 3331122331122333
        .db $33, $31, $11, $13, $31, $11, $13, $33    ; 3331111331111333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $03, $33, $03, $33, $03, $33, $03    ; 33.333.333.333.3
        .db $30, $03, $30, $03, $30, $03, $30, $03    ; 3..33..33..33..3
ghost2:
        .db $00, $00, $03, $33, $33, $30, $00, $00    ; .....333333.....
        .db $00, $03, $33, $33, $33, $33, $30, $00    ; ...3333333333...
        .db $00, $33, $33, $33, $33, $33, $33, $00    ; ..333333333333..
        .db $03, $31, $11, $13, $31, $11, $13, $30    ; .33111133111133.
        .db $03, $31, $12, $23, $31, $12, $23, $30    ; .33112233112233.
        .db $33, $31, $12, $23, $31, $12, $23, $33    ; 3331122331122333
        .db $33, $31, $11, $13, $31, $11, $13, $33    ; 3331111331111333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $30, $33, $30, $33, $30, $33, $30, $33    ; 3.333.333.333.33
        .db $00, $33, $00, $33, $00, $33, $00, $33    ; ..33..33..33..33
ghost3:
        .db $00, $00, $03, $33, $33, $30, $00, $00    ; .....333333.....
        .db $00, $03, $33, $33, $33, $33, $30, $00    ; ...3333333333...
        .db $00, $33, $33, $33, $33, $33, $33, $00    ; ..333333333333..
        .db $03, $31, $11, $13, $31, $11, $13, $30    ; .33111133111133.
        .db $03, $31, $12, $23, $31, $12, $23, $30    ; .33112233112233.
        .db $33, $31, $12, $23, $31, $12, $23, $33    ; 3331122331122333
        .db $33, $31, $11, $13, $31, $11, $13, $33    ; 3331111331111333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $33, $33, $33, $33, $33, $33, $33, $33    ; 3333333333333333
        .db $03, $33, $03, $33, $03, $33, $03, $33    ; .333.333.333.333
        .db $03, $30, $03, $30, $03, $30, $03, $30    ; .33..33..33..33.

texts:
        .dw NAMES + (2*32+12)*2
        .asciiz "SPRITES"
        .dw NAMES + (4*32+2)*2
        .asciiz "EACH GHOST: TWO 8X16 SPRITES"
        .dw NAMES + (6*32+6)*2
        .asciiz "4 FRAMES OF ANIMATION"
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
