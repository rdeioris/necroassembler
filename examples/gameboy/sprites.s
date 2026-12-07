; Sprites: three ghosts floating across the screen, animated over four frames.
; Each 16x16 ghost is four 8x8 objects (OAM entries). The right half is the left half drawn
; mirrored with the X flip attribute, the bottom tile cycles through four frames of a wobbling
; skirt, and the third ghost uses the second object palette (OBP1) to be darker.
;
;   necro -t gameboy -o sprites.gb examples/gameboy/sprites.s

.org $0000 $7FFF

.goto $100
.cartridge
.cartridge_title "SPRITES"

; work RAM
shadow  = $C000             ; 12 objects x 4 bytes, built during the frame, copied in the blank
frame   = $C100             ; frame counter
ghost_x = $C101             ; X of the three ghosts
index   = $C104             ; the ghost being built

GHOSTS  = 3
T_TOP   = 0                 ; tile 0: top half, tiles 1-4: bottom half, frames 0-3
T_BRICK = 5
T_GRASS = 6

start:
    DI
    LD SP,$E000
    CALL lcd_off

    ; object tiles always come from $8000 (tile 0-255)
    LD HL,ghost_top
    LD DE,VRAM
    LD BC,graphics_end - ghost_top
    CALL copy

    ; font at tile 32-90, one bitplane written twice: colour 3
    LD HL,font
    LD DE,VRAM + 32*16
    LD BC,font_end - font
.font:
    LD A,(HL+)
    LD (DE),A
    INC DE
    LD (DE),A
    INC DE
    DEC BC
    LD A,B
    OR C
    JR NZ,.font

    ; background: blank sky, a line of grass and bricks below, a title on top
    LD HL,TMAP0
    LD BC,32*32
    LD D,' '
    CALL fill
    LD HL,TMAP0 + 15*32
    LD BC,32
    LD D,T_GRASS
    CALL fill
    LD HL,TMAP0 + 16*32
    LD BC,2*32
    LD D,T_BRICK
    CALL fill
    LD HL,title
    LD DE,TMAP0 + 1*32 + 6
    CALL print

    ; OAM holds whatever was there at power on: clear all 40 entries (Y = 0 hides an object).
    ; With the LCD off OAM can be written at any time.
    LD HL,OAM
    LD BC,160
    LD D,0
    CALL fill

    ; starting positions
    XOR A
    LD (frame),A
    LD HL,ghost_x
    LD (HL+),A
    LD A,60
    LD (HL+),A
    LD A,120
    LD (HL),A

    ; palettes: BGP as usual; for objects colour 0 is always transparent, so OBP0 maps
    ; 1 white (eyes), 2 light grey (body), 3 black (outline); OBP1 makes the body dark grey.
    LD A,%11100100
    LDH (BGP),A
    LD A,%11010000
    LDH (OBP0),A
    LD A,%11100000
    LDH (OBP1),A
    ; LCD on, tiles at $8000, objects on (bit 1), 8x8 objects (bit 2 = 0), background on
    LD A,%10010011
    LDH (LCDC),A

main_loop:
    ; OAM is only accessible in the blanking periods: copy the shadow table in the vertical
    ; blank. 48 bytes fit easily; for all 40 objects the OAM DMA (see dma.s) is the usual way.
    CALL wait_vblank
    LD HL,shadow
    LD DE,OAM
    LD BC,GHOSTS*16
    CALL copy

    ; move: ghost 0 one pixel a frame, ghost 1 every other frame, ghost 2 two pixels a frame
    LD HL,frame
    INC (HL)
    LD A,(HL)
    AND 1
    LD C,A                  ; C = 1 every other frame
    LD HL,ghost_x
    LD A,1
    CALL step_x
    INC HL
    LD A,C
    CALL step_x
    INC HL
    LD A,2
    CALL step_x

    CALL build_shadow
    JR main_loop

; Adds A to the X at HL. OAM X is the screen column + 8, so X = 168 is just past the right
; edge and X = 0 just before the left edge: wrap from 168 back to 0.
step_x:
    ADD A,(HL)
    CP 168
    JR C,.ok
    SUB 168
.ok:
    LD (HL),A
    RET

; Builds the 4 objects of each ghost in the shadow table.
build_shadow:
    LD HL,shadow
    XOR A
    LD (index),A
.ghost:
    PUSH HL                 ; HL = where this ghost's 4 entries go
    ; DE -> this ghost's line of ghost_info (3 bytes)
    LD A,(index)
    LD E,A
    ADD A,A
    ADD A,E
    LD E,A
    LD D,0
    LD HL,ghost_info
    ADD HL,DE
    ; Y = base + bob[(frame/4 + phase) & 7]: bobbing up and down
    LD A,(frame)
    SRL A
    SRL A
    ADD A,(HL)              ; phase
    INC HL
    AND 7
    LD E,A
    LD D,0
    PUSH HL
    LD HL,bob
    ADD HL,DE
    LD C,(HL)
    POP HL
    LD A,(HL+)              ; base Y (OAM Y is the screen line + 16)
    ADD A,C
    LD C,A                  ; C = Y
    LD E,(HL)               ; E = attributes (palette)
    ; animation frame = (frame/8 + index) & 3: a new frame every 8 vertical blanks
    LD A,(frame)
    SRL A
    SRL A
    SRL A
    LD B,A
    LD A,(index)
    ADD A,B
    AND 3
    INC A                   ; bottom tiles are 1-4
    LD D,A                  ; D = bottom tile
    ; B = X (OAM X is the screen column + 8)
    LD A,(index)
    LD HL,ghost_x
    ADD A,L
    LD L,A
    LD B,(HL)
    POP HL
    CALL put_ghost
    LD A,(index)
    INC A
    LD (index),A
    CP GHOSTS
    JR NZ,.ghost
    RET

; Writes a 16x16 ghost as 4 objects at HL: B = X, C = Y, D = bottom tile, E = attributes.
; An OAM entry is Y, X, tile, attributes; attribute bit 5 flips the tile horizontally and
; bit 4 picks OBP1.
put_ghost:
    LD A,C                  ; top left
    LD (HL+),A
    LD A,B
    LD (HL+),A
    LD A,T_TOP
    LD (HL+),A
    LD A,E
    LD (HL+),A
    LD A,C                  ; top right: 8 pixels right, the same tile mirrored
    LD (HL+),A
    LD A,B
    ADD A,8
    LD (HL+),A
    LD A,T_TOP
    LD (HL+),A
    LD A,E
    OR %00100000
    LD (HL+),A
    LD A,C                  ; bottom left: 8 lines down
    ADD A,8
    LD (HL+),A
    LD A,B
    LD (HL+),A
    LD A,D
    LD (HL+),A
    LD A,E
    LD (HL+),A
    LD A,C                  ; bottom right
    ADD A,8
    LD (HL+),A
    LD A,B
    ADD A,8
    LD (HL+),A
    LD A,D
    LD (HL+),A
    LD A,E
    OR %00100000
    LD (HL+),A
    RET

; Waits for the start of the vertical blank (line 144), returning once per frame.
wait_vblank:
    LDH A,(LY)
    CP 144
    JR NC,wait_vblank       ; still in the previous blank: wait for it to end
.draw:
    LDH A,(LY)
    CP 144
    JR C,.draw              ; drawing lines 0-143: wait for line 144
    RET

lcd_off:
    LDH A,(LY)
    CP 144
    JR C,lcd_off
    XOR A
    LDH (LCDC),A
    RET

; Copies BC bytes from HL to DE.
copy:
    LD A,(HL+)
    LD (DE),A
    INC DE
    DEC BC
    LD A,B
    OR C
    JR NZ,copy
    RET

; Fills BC bytes at HL with D.
fill:
    LD A,D
    LD (HL+),A
    DEC BC
    LD A,B
    OR C
    JR NZ,fill
    RET

; Prints the zero-terminated string at HL to the map at DE.
print:
    LD A,(HL+)
    OR A
    RET Z
    LD (DE),A
    INC DE
    JR print

title:
    .db "SPRITES", 0

; per ghost: bob phase, base Y (+16), attributes (bit 4: OBP1)
ghost_info:
    .db 0, 16 + 32, %00000000
    .db 3, 16 + 64, %00000000
    .db 6, 16 + 92, %00010000

; vertical offsets for the bobbing, 8 steps
bob:
    .db 0, 1, 2, 3, 3, 2, 1, 0

; Tiles, one row per line: %bitplane0, %bitplane1 and the colour numbers drawn.
; Ghost: the left half only (the right half is mirrored).
ghost_top:
    .db %00000111,%00000111   ; .....333
    .db %00011000,%00011111   ; ...33222
    .db %00100000,%00111111   ; ..322222
    .db %01000000,%01111111   ; .3222222
    .db %01011110,%01100001   ; .3211112
    .db %10111110,%11001101   ; 32113312
    .db %10111110,%11001101   ; 32113312
    .db %10011110,%11100001   ; 32211112
ghost_bottom:
; frame 0
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10001000,%11111111   ; 32223222
    .db %11011101,%11011101   ; 33.333.3
; frame 1
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000100,%11111111   ; 32222322
    .db %11101110,%11101110   ; 333.333.
; frame 2
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10100010,%11111111   ; 32322232
    .db %10111011,%10111011   ; 3.333.33
; frame 3
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %10000000,%11111111   ; 32222222
    .db %11000100,%11111111   ; 33222322
    .db %01110111,%01110111   ; .333.333
brick_tile:
    .db %11111111,%11111111   ; 33333333
    .db %10001000,%01110111   ; 12221222
    .db %10001000,%01110111   ; 12221222
    .db %00010000,%11111111   ; 22232222
    .db %11111111,%11111111   ; 33333333
    .db %00100010,%11011101   ; 22122212
    .db %00100010,%11011101   ; 22122212
    .db %10000010,%11111111   ; 32222232
grass_tile:
    .db %00000000,%00000000   ; ........
    .db %00000000,%00000000   ; ........
    .db %01000010,%00000000   ; .1....1.
    .db %01010010,%00000000   ; .1.1..1.
    .db %11010110,%00000000   ; 11.1.11.
    .db %11101110,%00010000   ; 1112111.
    .db %01010101,%10101010   ; 21212121
    .db %00000000,%11111111   ; 22222222
graphics_end:

; 8x8 font, one bit per pixel, for the characters 32 (space) to 90 (Z): tile number = ASCII code
font:
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; space
    .db $10,$10,$10,$10,$10,$00,$10,$00   ; !
    .db $28,$28,$00,$00,$00,$00,$00,$00   ; "
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; #
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; $
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; %
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; &
    .db $10,$10,$20,$00,$00,$00,$00,$00   ; '
    .db $08,$10,$20,$20,$20,$10,$08,$00   ; (
    .db $20,$10,$08,$08,$08,$10,$20,$00   ; )
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; *
    .db $00,$10,$10,$7C,$10,$10,$00,$00   ; +
    .db $00,$00,$00,$00,$30,$10,$20,$00   ; ,
    .db $00,$00,$00,$7C,$00,$00,$00,$00   ; -
    .db $00,$00,$00,$00,$00,$30,$30,$00   ; .
    .db $00,$04,$08,$10,$20,$40,$00,$00   ; /
    .db $38,$44,$4C,$54,$64,$44,$38,$00   ; 0
    .db $10,$30,$10,$10,$10,$10,$38,$00   ; 1
    .db $38,$44,$04,$08,$10,$20,$7C,$00   ; 2
    .db $7C,$08,$10,$08,$04,$44,$38,$00   ; 3
    .db $08,$18,$28,$48,$7C,$08,$08,$00   ; 4
    .db $7C,$40,$78,$04,$04,$44,$38,$00   ; 5
    .db $18,$20,$40,$78,$44,$44,$38,$00   ; 6
    .db $7C,$04,$08,$10,$20,$20,$20,$00   ; 7
    .db $38,$44,$44,$38,$44,$44,$38,$00   ; 8
    .db $38,$44,$44,$3C,$04,$08,$30,$00   ; 9
    .db $00,$30,$30,$00,$30,$30,$00,$00   ; :
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; ;
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; <
    .db $00,$00,$7C,$00,$7C,$00,$00,$00   ; =
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; >
    .db $38,$44,$04,$08,$10,$00,$10,$00   ; ?
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; @
    .db $38,$44,$44,$7C,$44,$44,$44,$00   ; A
    .db $78,$44,$44,$78,$44,$44,$78,$00   ; B
    .db $38,$44,$40,$40,$40,$44,$38,$00   ; C
    .db $78,$44,$44,$44,$44,$44,$78,$00   ; D
    .db $7C,$40,$40,$78,$40,$40,$7C,$00   ; E
    .db $7C,$40,$40,$78,$40,$40,$40,$00   ; F
    .db $38,$44,$40,$5C,$44,$44,$3C,$00   ; G
    .db $44,$44,$44,$7C,$44,$44,$44,$00   ; H
    .db $38,$10,$10,$10,$10,$10,$38,$00   ; I
    .db $1C,$08,$08,$08,$08,$48,$30,$00   ; J
    .db $44,$48,$50,$60,$50,$48,$44,$00   ; K
    .db $40,$40,$40,$40,$40,$40,$7C,$00   ; L
    .db $44,$6C,$54,$54,$44,$44,$44,$00   ; M
    .db $44,$44,$64,$54,$4C,$44,$44,$00   ; N
    .db $38,$44,$44,$44,$44,$44,$38,$00   ; O
    .db $78,$44,$44,$78,$40,$40,$40,$00   ; P
    .db $38,$44,$44,$44,$54,$48,$34,$00   ; Q
    .db $78,$44,$44,$78,$50,$48,$44,$00   ; R
    .db $3C,$40,$40,$38,$04,$04,$78,$00   ; S
    .db $7C,$10,$10,$10,$10,$10,$10,$00   ; T
    .db $44,$44,$44,$44,$44,$44,$38,$00   ; U
    .db $44,$44,$44,$44,$44,$28,$10,$00   ; V
    .db $44,$44,$44,$54,$54,$54,$28,$00   ; W
    .db $44,$44,$28,$10,$28,$44,$44,$00   ; X
    .db $44,$44,$28,$10,$10,$10,$10,$00   ; Y
    .db $7C,$04,$08,$10,$20,$40,$7C,$00   ; Z
font_end:
