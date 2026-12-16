; Sprites: eight balls circling at their own speeds, two of them doubled in size.
; The VIC-II draws 8 sprites of 24x21 pixels over the screen. Each has an X (9 bits: the 8 low
; ones in SPnX, the ninth in MSIGX, since the screen is 320 wide plus the borders), a Y, a colour
; and a pointer: the last 8 bytes of the screen RAM ($07F8-$07FF) give the 64-byte block of
; its shape, block n at address n * 64 in the VIC's 16 KiB bank. XXPAND and YXPAND double them.
; The positions change once a frame, in the bottom border.
;
;   necro -t c64 -o sprites.prg examples/c64/sprites.s

.org $0801
.basic_sys

phases  = $02                   ; 8 bytes: each sprite's angle, 0-255 for a full turn
x_low   = $0A
msb     = $0B                   ; MSIGX being built, one bit per sprite
half    = $0C

POINTERS = $07F8                ; the sprite pointers, after the 1000 screen codes

start:
    LDA #0
    STA EXTCOL
    STA BGCOL0                  ; black

    ; clear the screen: spaces
    LDX #0
    LDA #$20
.clear:
    STA $0400,X
    STA $0500,X
    STA $0600,X
    STA $06E8,X
    INX
    BNE .clear

    ; all 8 sprites: the same shape, their colours, spread around the circle
    LDX #7
.setup:
    LDA #ball / 64              ; the shape's block in bank 0
    STA POINTERS,X
    LDA colours,X
    STA SP0COL,X
    TXA
    ASL
    ASL
    ASL
    ASL
    ASL                         ; 32 * sprite: an eighth of a turn apart
    STA phases,X
    DEX
    BPL .setup

    LDA #%10000001
    STA XXPAND                  ; sprites 0 and 7: twice as wide...
    STA YXPAND                  ; ...and twice as tall
    LDA #$FF
    STA SPENA                   ; all on

.frame:
    LDA #250
.wait:
    CMP RASTER                  ; the bottom border: the sprites are not being drawn
    BNE .wait

    LDY #7                      ; the sprite
.sprite:
    LAX phases,Y                ; A = X = the angle: X reads the sine now, A makes the next angle
    CLC
    ADC speeds,Y
    STA phases,Y
    LDA sine,X
    CLC
    ADC #32                     ; x = 32-287
    STA x_low
    ROL msb                     ; the carry is bit 8: sprite 7 ends up in bit 7
    TXA
    CLC
    ADC #64                     ; a quarter of a turn on: y follows the cosine
    TAX
    LDA sine,X
    LSR
    STA half
    LSR
    CLC
    ADC half                    ; 3/4 of the sine: 0-190
    ADC #40                     ; y = 40-230
    PHA
    TYA
    ASL
    TAX                         ; 2 * sprite: its SPnX/SPnY pair
    PLA
    STA SP0Y,X
    LDA x_low
    STA SP0X,X
    DEY
    BPL .sprite
    LDA msb
    STA MSIGX
    JMP .frame

; how far each sprite turns a frame
speeds:
    .db 1, 2, 3, 1, 2, 3, 1, 2

colours:
    .db 2, 7, 5, 14, 10, 13, 15, 1

; 127.5 + 127.5 * sin(2 pi i / 256)
sine:
    .db 128, 131, 134, 137, 140, 143, 146, 149, 152, 155, 158, 162, 165, 167, 170, 173
    .db 176, 179, 182, 185, 188, 190, 193, 196, 198, 201, 203, 206, 208, 211, 213, 215
    .db 218, 220, 222, 224, 226, 228, 230, 232, 234, 235, 237, 238, 240, 241, 243, 244
    .db 245, 246, 248, 249, 250, 250, 251, 252, 253, 253, 254, 254, 254, 255, 255, 255
    .db 255, 255, 255, 255, 254, 254, 254, 253, 253, 252, 251, 250, 250, 249, 248, 246
    .db 245, 244, 243, 241, 240, 238, 237, 235, 234, 232, 230, 228, 226, 224, 222, 220
    .db 218, 215, 213, 211, 208, 206, 203, 201, 198, 196, 193, 190, 188, 185, 182, 179
    .db 176, 173, 170, 167, 165, 162, 158, 155, 152, 149, 146, 143, 140, 137, 134, 131
    .db 128, 124, 121, 118, 115, 112, 109, 106, 103, 100, 97, 93, 90, 88, 85, 82
    .db 79, 76, 73, 70, 67, 65, 62, 59, 57, 54, 52, 49, 47, 44, 42, 40
    .db 37, 35, 33, 31, 29, 27, 25, 23, 21, 20, 18, 17, 15, 14, 12, 11
    .db 10, 9, 7, 6, 5, 5, 4, 3, 2, 2, 1, 1, 1, 0, 0, 0
    .db 0, 0, 0, 0, 1, 1, 1, 2, 2, 3, 4, 5, 5, 6, 7, 9
    .db 10, 11, 12, 14, 15, 17, 18, 20, 21, 23, 25, 27, 29, 31, 33, 35
    .db 37, 40, 42, 44, 47, 49, 52, 54, 57, 59, 62, 65, 67, 70, 73, 76
    .db 79, 82, 85, 88, 90, 93, 97, 100, 103, 106, 109, 112, 115, 118, 121, 124

; The ball: 21 rows of 3 bytes, 1 = the sprite's colour, 0 = see-through. The block must start
; on a multiple of 64.
.align 64
ball:
    .db %00000000, %00111100, %00000000
    .db %00000001, %11111111, %10000000
    .db %00000011, %11111111, %11000000
    .db %00001111, %11111111, %11110000
    .db %00001100, %00111111, %11110000
    .db %00011100, %00111111, %11111000
    .db %00011000, %00011111, %11111000
    .db %00111100, %00111111, %11111100
    .db %00111100, %00111111, %11111100
    .db %00111111, %11111111, %11111100
    .db %00111111, %11111111, %11111100
    .db %00111111, %11111111, %11111100
    .db %00111111, %11111111, %11111100
    .db %00111111, %11111111, %11111100
    .db %00011111, %11111111, %11111000
    .db %00011111, %11111111, %11111000
    .db %00001111, %11111111, %11110000
    .db %00001111, %11111111, %11110000
    .db %00000011, %11111111, %11000000
    .db %00000001, %11111111, %10000000
    .db %00000000, %00111100, %00000000
