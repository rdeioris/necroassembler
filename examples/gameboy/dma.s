; DMA: all 40 objects spinning in two rings, copied to OAM each frame by OAM DMA.
; The program builds the 160-byte object table in work RAM at $C100; in the vertical blank a
; routine in high RAM writes $C1 to the DMA register, and the hardware copies $C100-$C19F to
; OAM ($FE00) in 160 machine cycles, far faster than a copy loop could. During the transfer
; the CPU can only read high RAM ($FF80-$FFFE), so that routine must run from there.
;
;   necro -t gameboy -o dma.gb examples/gameboy/dma.s

.org $0000 $7FFF

.goto $40
    JP vblank_handler

.goto $100
.cartridge
.cartridge_title "DMA"

shadow = $C100              ; the OAM copy: DMA sources are whole pages ($XX00-$XX9F)
angle  = $C000              ; the rings' rotation

OUTER  = 32                 ; objects in the outer ring
INNER  = 8                  ; and in the inner one: 40 in all, every object there is
T_STAR = 1
T_ORB  = 2

start:
    DI
    LD SP,$E000
    CALL lcd_off

    ; Copy the DMA routine to high RAM. It is assembled for HRAM with .logical, so its
    ; labels have the addresses it will run at, while its bytes stay here in ROM.
    LD HL,dma_routine
    LD DE,HRAM
    LD BC,dma_routine_end - dma_routine
    CALL copy

    LD HL,star_tiles
    LD DE,VRAM + T_STAR*16
    LD BC,32
    CALL copy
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
    LD HL,TMAP0
    LD BC,32*32
    LD D,' '
    CALL fill
    LD HL,texts
    CALL draw_strings

    XOR A
    LD (angle),A
    CALL build_shadow       ; a full table before the first transfer

    LD A,%11100100
    LDH (BGP),A
    LDH (OBP0),A
    LD A,%00000001          ; only the vertical blank interrupt
    LDH (IE),A
    XOR A
    LDH (IF),A
    LD A,%10010011          ; LCD on, tiles at $8000, objects on, background on
    LDH (LCDC),A
    EI

main_loop:
    HALT                    ; wait for the vertical blank handler to have copied the table
    NOP
    LD HL,angle
    INC (HL)
    CALL build_shadow       ; then build the next one, during the frame
    JR main_loop

; The vertical blank: start the transfer of the shadow table to OAM.
vblank_handler:
    PUSH AF
    LD A,>shadow            ; the source page, $C1
    CALL hram_dma
    POP AF
    RETI

; Builds the 40 entries: object i of the outer ring at angle 2i + angle, of the inner ring
; at 8i - 2 x angle (the other way round). x and y come from one sine table, cosine = sine
; a quarter turn (16 steps) later. The LCD draws at most 10 objects on a line (the first 10
; in OAM order), so where the ring crowds many stars onto the same lines a few rows can drop out.
build_shadow:
    LD HL,shadow
    LD A,(angle)
    LD C,A                  ; C = the angle of object 0
    LD B,OUTER
.outer:
    LD A,C
    ADD A,16                ; cosine for Y
    CALL sine_of
    ADD A,16 + 16           ; Y: 16 lines down (OAM Y is the screen line + 16)
    LD (HL+),A
    LD A,C
    CALL sine_of
    ADD A,8 + 20            ; X: centred (OAM X is the screen column + 8)
    LD (HL+),A
    LD A,T_STAR
    LD (HL+),A
    XOR A
    LD (HL+),A
    INC C
    INC C                   ; 64 steps a turn, 32 objects: 2 steps apart
    DEC B
    JR NZ,.outer

    LD A,(angle)
    ADD A,A
    CPL                     ; -2 x angle - 1: the inner ring turns the other way
    LD C,A
    LD B,INNER
.inner:
    LD A,C
    ADD A,16
    CALL sine_of
    SRL A                   ; half the radius
    ADD A,16 + 16 + 28
    LD (HL+),A
    LD A,C
    CALL sine_of
    SRL A
    ADD A,8 + 20 + 28
    LD (HL+),A
    LD A,T_ORB
    LD (HL+),A
    XOR A
    LD (HL+),A
    LD A,C
    ADD A,8
    LD C,A
    DEC B
    JR NZ,.inner
    RET

; A = sine[A & 63], 0-112.
sine_of:
    PUSH HL
    AND 63
    LD HL,sine
    ADD A,L
    LD L,A
    JR NC,.ok
    INC H
.ok:
    LD A,(HL)
    POP HL
    RET

; The OAM DMA routine, copied to HRAM at start-up. Writing a page number to DMA ($FF46)
; starts the transfer; it takes 160 machine cycles, and meanwhile the CPU cannot read ROM or
; work RAM, so it waits here in HRAM: 40 x (DEC A + JR NZ) = 40 x 4 cycles = 160.
dma_routine:
.logical HRAM
hram_dma:
    LDH (DMA),A
    LD A,40
.wait:
    DEC A
    JR NZ,.wait
    RET
.endlogical
dma_routine_end:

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

; Draws a list of strings: a map address, then tile numbers ended by 0; address 0 ends it.
draw_strings:
    LD A,(HL+)
    LD E,A
    LD A,(HL+)
    LD D,A
    OR E
    RET Z
.char:
    LD A,(HL+)
    OR A
    JR Z,draw_strings
    LD (DE),A
    INC DE
    JR .char

.macro AT x, y
    .dw TMAP0 + (y)*32 + (x)
.endmacro

texts:
    AT 6, 0
    .db "OAM DMA", 0
    AT 5, 17
    .db "40 OBJECTS", 0
    .dw 0

; 64 steps of a sine wave, 0-112
sine:
    .db 56, 61, 67, 72, 77, 82, 87, 92, 96, 99, 103, 105, 108, 110, 111, 112
    .db 112, 112, 111, 110, 108, 105, 103, 99, 96, 92, 87, 82, 77, 72, 67, 61
    .db 56, 51, 45, 40, 35, 30, 25, 20, 16, 13, 9, 7, 4, 2, 1, 0
    .db 0, 0, 1, 2, 4, 7, 9, 13, 16, 20, 25, 30, 35, 40, 45, 51

; Tiles, one row per line: %bitplane0, %bitplane1 and the colour numbers drawn.
star_tiles:
; tile 1: a star
    .db %00011000,%00011000   ; ...33...
    .db %00011000,%00011000   ; ...33...
    .db %00111100,%00100100   ; ..3113..
    .db %11111111,%11000011   ; 33111133
    .db %01111110,%01000010   ; .311113.
    .db %00111100,%00100100   ; ..3113..
    .db %01100110,%01100110   ; .33..33.
    .db %01000010,%01000010   ; .3....3.
; tile 2: a small orb
    .db %00000000,%00000000   ; ........
    .db %00111000,%00111000   ; ..333...
    .db %01110100,%01001100   ; .31123..
    .db %01100100,%01011100   ; .31223..
    .db %01000100,%01111100   ; .32223..
    .db %00111000,%00111000   ; ..333...
    .db %00000000,%00000000   ; ........
    .db %00000000,%00000000   ; ........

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
