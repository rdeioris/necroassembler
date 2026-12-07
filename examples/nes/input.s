; Input: reading controller 1; each button lights up and the d-pad moves a ball.
; The controller is a shift register: writing 1 then 0 to $4016 latches the eight buttons,
; then eight reads of $4016 return them one per read in bit 0 (A, B, Select, Start, Up, Down,
; Left, Right). The NMI redraws one tile per button; A turns the ball red, B makes it faster.
;
;   necro -t nes -o input.nes examples/nes/input.s

.cartridge
.cartridge_prg_roms 1           ; 16 KiB of program at $C000
.cartridge_chr_roms 1           ; 8 KiB of tiles

.org $C000

ptr     = $00                   ; pointer for draw_text
frame   = $02                   ; incremented by the NMI
buttons = $03                   ; bit 7 A, 6 B, 5 Select, 4 Start, 3 Up, 2 Down, 1 Left, 0 Right
ball_x  = $04
ball_y  = $05
speed   = $06
oam     = $0200                 ; sprite table copy, sent to the PPU by the NMI

BUTTON_A      = %10000000
BUTTON_B      = %01000000
BUTTON_UP     = %00001000
BUTTON_DOWN   = %00000100
BUTTON_LEFT   = %00000010
BUTTON_RIGHT  = %00000001

; A string for draw_text: the PPU address of its first character, high byte first (the order
; PPUADDR wants), then the characters (tile number = ASCII code), then 0. Columns 32-63 are in
; nametable 1 ($2400), to the right of nametable 0 ($2000).
.macro text row, col, str
    .db >($2000 + (col / 32) * $400 + row * 32 + col % 32), <($2000 + row * 32 + col % 32)
    .db str, 0
.endmacro

reset:
    SEI                         ; mask IRQs while we set up
    CLD                         ; the 2A03 has no decimal mode, but be tidy
    LDX #$40
    STX JOY2                    ; $4017 = $40: APU frame counter IRQ off
    LDX #$FF
    TXS                         ; stack at $01FF
    INX                         ; X = 0
    STX PPUCTRL                 ; no NMI yet
    STX PPUMASK                 ; rendering off: the PPU memory is ours to write
    STX DMC_FREQ                ; no DMC IRQ

    ; The PPU ignores PPUCTRL/PPUMASK/PPUSCROLL/PPUADDR writes for about 30000 cycles after
    ; power on: wait for two vertical blanks (bit 7 of PPUSTATUS), clearing RAM in between.
    BIT PPUSTATUS               ; reading PPUSTATUS clears a stale vblank flag
.vblank1:
    BIT PPUSTATUS               ; BIT copies bit 7 into N
    BPL .vblank1
    TXA                         ; A = 0
.clear_ram:
    STA $0000,X
    STA $0100,X
    STA $0300,X
    STA $0400,X
    STA $0500,X
    STA $0600,X
    STA $0700,X
    INX
    BNE .clear_ram
    LDA #$FF                    ; the OAM copy at $0200: Y = $FF puts a sprite below the screen
.clear_oam:
    STA oam,X
    INX
    BNE .clear_oam
.vblank2:
    BIT PPUSTATUS
    BPL .vblank2

    JSR load_palettes
    JSR clear_nametables
    LDA #<texts
    STA ptr
    LDA #>texts
    STA ptr+1
    JSR draw_text
    ; attribute table: the column of buttons (tile column 10) in palette 1
    LDX #2                      ; attribute rows 2-5: tile rows 8-23
.attr:
    LDA #$23
    STA PPUADDR
    TXA
    ASL
    ASL
    ASL                         ; 8 bytes per attribute row
    ORA #$C2                    ; $23C0 + row * 8 + column 2 (tile columns 8-11)
    STA PPUADDR
    LDA #%01000100              ; right half (columns 10-11), top and bottom: palette 1
    STA PPUDATA
    INX
    CPX #6
    BNE .attr

    LDA #176
    STA ball_x
    LDA #120
    STA ball_y

    BIT PPUSTATUS
    LDA #0
    STA PPUSCROLL
    STA PPUSCROLL
    LDA #%10000000              ; NMI on
    STA PPUCTRL
    LDA #%00011110              ; background and sprites on
    STA PPUMASK

main:
    LDA frame
.wait:
    CMP frame                   ; one pass per frame
    BEQ .wait

    JSR read_controller

    LDA #1                      ; B held: two pixels a frame
    BIT buttons                 ; BIT: N = bit 7 (A), V = bit 6 (B)
    BVC .slow
    LDA #2
.slow:
    STA speed

    LDA buttons
    AND #BUTTON_RIGHT
    BEQ .not_right
    LDA ball_x
    CLC
    ADC speed
    CMP #241
    BCS .not_right              ; keep it on the screen
    STA ball_x
.not_right:
    LDA buttons
    AND #BUTTON_LEFT
    BEQ .not_left
    LDA ball_x
    SEC
    SBC speed
    BCC .not_left
    STA ball_x
.not_left:
    LDA buttons
    AND #BUTTON_DOWN
    BEQ .not_down
    LDA ball_y
    CLC
    ADC speed
    CMP #224
    BCS .not_down
    STA ball_y
.not_down:
    LDA buttons
    AND #BUTTON_UP
    BEQ .not_up
    LDA ball_y
    SEC
    SBC speed
    CMP #8
    BCC .not_up
    STA ball_y
.not_up:

    ; the ball is sprite 0
    LDA ball_y
    STA oam+0                   ; Y
    LDA #$82
    STA oam+1                   ; tile
    LDA #0                      ; sprite palette 0 (blue)...
    BIT buttons
    BPL .colour
    LDA #1                      ; ...or 1 (red) while A is held
.colour:
    STA oam+2                   ; attributes
    LDA ball_x
    STA oam+3                   ; X
    JMP main

; Reads controller 1 into buttons. Writing 1 to $4016 makes the controller keep reloading its
; shift register with the buttons; writing 0 freezes it, and each read of $4016 then returns
; the next button in bit 0.
read_controller:
    LDA #1
    STA JOY1                    ; strobe on
    STA buttons                 ; a 1 in bit 0: it reaches the carry after eight shifts
    LSR                         ; A = 0
    STA JOY1                    ; strobe off: the buttons are latched
.bit:
    LDA JOY1
    LSR                         ; bit 0 (1 = pressed) into the carry
    ROL buttons                 ; and into buttons; the marker bit moves up
    BCC .bit                    ; until the marker falls out: 8 buttons read
    RTS

; The vertical blank interrupt: sprite DMA, then one tile per button (pressed or not), then
; the scroll, since PPUADDR writes overwrite it.
nmi:
    PHA
    TXA
    PHA
    LDA #0
    STA OAMADDR
    LDA #>oam
    STA OAMDMA                  ; copy $0200-$02FF to the sprites

    LDA buttons
    STA ptr+1                   ; a copy to shift (ptr is free once the screen is drawn)
    LDX #0
.button:
    LDA light_hi,X
    STA PPUADDR
    LDA light_lo,X
    STA PPUADDR
    LDA #$80                    ; released
    ASL ptr+1                   ; next button, from bit 7 (A) down to bit 0 (Right)
    BCC .released
    LDA #$81                    ; pressed
.released:
    STA PPUDATA
    INX
    CPX #8
    BNE .button

    LDA #0
    STA PPUSCROLL
    STA PPUSCROLL
    INC frame
    PLA
    TAX
    PLA
irq:
    RTI

; Copies the 32 bytes at palettes to the PPU's palette RAM ($3F00-$3F1F).
load_palettes:
    LDA #$3F
    STA PPUADDR                 ; PPUADDR takes the high byte first...
    LDA #$00
    STA PPUADDR                 ; ...then the low byte
    LDX #0
.copy:
    LDA palettes,X
    STA PPUDATA                 ; each write advances the address by 1 (PPUCTRL bit 2 = 0)
    INX
    CPX #32
    BNE .copy
    RTS

; Fills nametables 0 and 1 ($2000-$27FF: tiles and attribute tables) with 0.
clear_nametables:
    LDA #$20
    STA PPUADDR
    LDA #$00
    STA PPUADDR
    LDX #0
    LDY #8                      ; 8 x 256 bytes
.fill:
    STA PPUDATA
    INX
    BNE .fill
    DEY
    BNE .fill
    RTS

; Writes a list of strings made with the text macro, ended by a 0 byte; ptr points at it.
draw_text:
    LDY #0
    LDA (ptr),Y                 ; high byte of the address, or 0 at the end of the list
    BEQ .done
    STA PPUADDR
    INY
    LDA (ptr),Y
    STA PPUADDR
.char:
    INY
    LDA (ptr),Y
    BEQ .next
    STA PPUDATA                 ; consecutive characters: the address advances by itself
    JMP .char
.next:
    INY                         ; step over the 0 and move the pointer past the string
    TYA
    CLC
    ADC ptr
    STA ptr
    BCC draw_text
    INC ptr+1
    JMP draw_text
.done:
    RTS

; PPU addresses of the button lights: column 10 of rows 8, 10, ... 22.
light_hi:
.repeat 8, i
    .db >($2000 + (8 + i * 2) * 32 + 10)
.endrepeat
light_lo:
.repeat 8, i
    .db <($2000 + (8 + i * 2) * 32 + 10)
.endrepeat

texts:
    text  3,  7, "INPUT: CONTROLLER 1"
    text  8, 12, "A"
    text 10, 12, "B"
    text 12, 12, "SELECT"
    text 14, 12, "START"
    text 16, 12, "UP"
    text 18, 12, "DOWN"
    text 20, 12, "LEFT"
    text 22, 12, "RIGHT"
    text 25,  4, "D-PAD MOVES THE BALL,"
    text 27,  4, "A TURNS IT RED, B IS FAST"
    .db 0

palettes:
    .db $0F, $30, $10, $00      ; background 0: white text
    .db $0F, $2A, $10, $00      ; background 1: the lights, green when lit, grey ring
    .db $0F, $30, $10, $00
    .db $0F, $30, $10, $00
    .db $0F, $21, $30, $11      ; sprite 0: blue ball, white shine, dark blue shade
    .db $0F, $16, $36, $06      ; sprite 1: red ball
    .db $0F, $30, $10, $00
    .db $0F, $30, $10, $00

.goto $FFFA
    .dw nmi, reset, irq

; ----------------------------------------------------------------------------------------------
; CHR ROM: 8 KiB of tiles, 16 bytes each: 8 bytes of bit 0 of each row (left pixel = bit 7),
; then 8 bytes of bit 1. Tiles $20-$5A are the font, so a character's tile is its ASCII code.
; ----------------------------------------------------------------------------------------------
.org $0000 $1FFF

; A font glyph: one bit plane, drawn in colour 1.
.macro glyph r0, r1, r2, r3, r4, r5, r6, r7
    .db r0, r1, r2, r3, r4, r5, r6, r7
    .db 0, 0, 0, 0, 0, 0, 0, 0
.endmacro

.goto $02C0                   ; tile $2C = ','
    glyph $00,$00,$00,$00,$30,$10,$20,$00   ; ,
    glyph $00,$00,$00,$7C,$00,$00,$00,$00   ; -
.goto $0310                   ; tile $31 = '1'
    glyph $10,$30,$10,$10,$10,$10,$38,$00   ; 1
.goto $03A0                   ; tile $3A = ':'
    glyph $00,$30,$30,$00,$30,$30,$00,$00   ; :
.goto $0410                   ; tile $41 = 'A'
    glyph $38,$44,$44,$7C,$44,$44,$44,$00   ; A
    glyph $78,$44,$44,$78,$44,$44,$78,$00   ; B
    glyph $38,$44,$40,$40,$40,$44,$38,$00   ; C
    glyph $70,$48,$44,$44,$44,$48,$70,$00   ; D
    glyph $7C,$40,$40,$78,$40,$40,$7C,$00   ; E
    glyph $7C,$40,$40,$78,$40,$40,$40,$00   ; F
    glyph $38,$44,$40,$5C,$44,$44,$3C,$00   ; G
    glyph $44,$44,$44,$7C,$44,$44,$44,$00   ; H
    glyph $38,$10,$10,$10,$10,$10,$38,$00   ; I
.goto $04C0                   ; tile $4C = 'L'
    glyph $40,$40,$40,$40,$40,$40,$7C,$00   ; L
    glyph $44,$6C,$54,$54,$44,$44,$44,$00   ; M
    glyph $44,$44,$64,$54,$4C,$44,$44,$00   ; N
    glyph $38,$44,$44,$44,$44,$44,$38,$00   ; O
    glyph $78,$44,$44,$78,$40,$40,$40,$00   ; P
.goto $0520                   ; tile $52 = 'R'
    glyph $78,$44,$44,$78,$50,$48,$44,$00   ; R
    glyph $3C,$40,$40,$38,$04,$04,$78,$00   ; S
    glyph $7C,$10,$10,$10,$10,$10,$10,$00   ; T
    glyph $44,$44,$44,$44,$44,$44,$38,$00   ; U
    glyph $44,$44,$44,$44,$44,$28,$10,$00   ; V
    glyph $44,$44,$44,$54,$54,$54,$28,$00   ; W

.goto $0800                   ; tile $80
; tile $80: a button, released
;   ..3333..
;   .3....3.
;   3......3
;   3......3
;   3......3
;   3......3
;   .3....3.
;   ..3333..
    .db $3C,$42,$81,$81,$81,$81,$42,$3C   ; plane 0
    .db $3C,$42,$81,$81,$81,$81,$42,$3C   ; plane 1
; tile $81: a button, pressed
;   ..3333..
;   .311113.
;   31111113
;   31111113
;   31111113
;   31111113
;   .311113.
;   ..3333..
    .db $3C,$7E,$FF,$FF,$FF,$FF,$7E,$3C   ; plane 0
    .db $3C,$42,$81,$81,$81,$81,$42,$3C   ; plane 1
; tile $82: the ball
;   ..1111..
;   .122111.
;   11221111
;   11111111
;   11111113
;   11111133
;   .111133.
;   ..3333..
    .db $3C,$4E,$CF,$FF,$FF,$FF,$7E,$3C   ; plane 0
    .db $00,$30,$30,$00,$01,$03,$06,$3C   ; plane 1
