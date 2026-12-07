; Palette: a fade in from black, a line of text that fades out and back, and colour cycling.
; Nothing on the screen is redrawn: the NMI rewrites the 32 bytes of palette RAM ($3F00-$3F1F)
; every frame from a copy in RAM. Fading darkens each colour by steps of $10 (the brightness
; part of an NES colour number); cycling rotates six colours through the stripes' palettes.
;
;   necro -t nes -o palette.nes examples/nes/palette.s

.cartridge
.cartridge_prg_roms 1           ; 16 KiB of program at $C000
.cartridge_chr_roms 1           ; 8 KiB of tiles

.org $C000

ptr        = $00                ; pointer for draw_text
frame      = $02                ; incremented by the NMI
fade_all   = $03                ; darkness of the whole screen, 0 (normal) - 4 (black)
fade_text  = $04                ; extra darkness of background palette 0 (the fading line)
level      = $05                ; darkness x $10 while building the palette
oam        = $0200              ; (cleared by the start-up code, no sprites here)
colours    = $0300              ; 32 bytes: the palette before fading
rainbow    = $0320              ; 6 bytes: the cycling colours, in their current order
pal_buffer = $0340              ; 32 bytes: the palette the NMI sends to the PPU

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

    JSR clear_nametables
    LDA #<texts
    STA ptr
    LDA #>texts
    STA ptr+1
    JSR draw_text

    ; ---- eight stripes, two rows each, rows 6-21: tiles of colour 1, 2, 3, 1, 2, 3...
    LDA #$20
    STA PPUADDR
    LDA #$C0                    ; $2000 + 6 * 32
    STA PPUADDR
    LDY #0
.stripe:
    LDA stripe_tiles,Y
    LDX #64                     ; two rows
.tile:
    STA PPUDATA
    DEX
    BNE .tile
    INY
    CPY #8
    BNE .stripe
    ; ---- attribute table: stripes 0-2 in palette 1, 3-5 in palette 2, the text in 0 and 3
    LDA #$23
    STA PPUADDR
    LDA #$C0
    STA PPUADDR
    LDX #0
.attr_row:
    LDA attribute_rows,X
    LDY #8
.attr:
    STA PPUDATA
    DEY
    BNE .attr
    INX
    CPX #8
    BNE .attr_row

    ; ---- the starting palette and rainbow order; black until the NMI's first upload
    LDX #31
.copy:
    LDA palettes,X
    STA colours,X
    LDA #$0F
    STA pal_buffer,X
    DEX
    BPL .copy
    LDX #5
.rainbow:
    LDA rainbow_start,X
    STA rainbow,X
    DEX
    BPL .rainbow
    LDA #4
    STA fade_all                ; start black, then fade in

    BIT PPUSTATUS
    LDA #0
    STA PPUSCROLL
    STA PPUSCROLL
    LDA #%10000000              ; NMI on
    STA PPUCTRL
    LDA #%00001010              ; background on
    STA PPUMASK

main:
    LDA frame
.wait:
    CMP frame                   ; one pass per frame
    BEQ .wait

    ; ---- fade in: one step every 8 frames until fade_all is 0
    LDA frame
    AND #7
    BNE .no_fade
    LDA fade_all
    BEQ .no_fade
    DEC fade_all
.no_fade:
    ; ---- the text line: darkness from a table, one step every 4 frames
    LDA frame
    LSR
    LSR
    AND #31
    TAX
    LDA text_fade,X
    STA fade_text

    ; ---- colour cycling: every 4 frames rotate the six rainbow colours by one place...
    LDA frame
    AND #3
    BNE .build
    LDA rainbow+5
    STA level                   ; (level is free until .build)
    LDX #4
.rotate:
    LDA rainbow,X
    STA rainbow+1,X
    DEX
    BPL .rotate
    LDA level
    STA rainbow+0
    ; ...and put them in colours 1-3 of background palettes 1 and 2
    LDX #2
.place:
    LDA rainbow,X
    STA colours+5,X             ; palette 1: $3F05-$3F07
    LDA rainbow+3,X
    STA colours+9,X             ; palette 2: $3F09-$3F0B
    DEX
    BPL .place

.build:
    ; ---- pal_buffer = colours, darkened. NES colour numbers are $LH: H the hue (0-$F),
    ; L the brightness (0-3). Darkening subtracts $10; below $0x the colour becomes black ($0F).
    LDX #31
.colour:
    LDA fade_all
    CPX #4
    BCS .level                  ; entries 1-3 (palette 0) also get the text's fade
    CPX #0
    BEQ .level
    CLC
    ADC fade_text
.level:
    ASL
    ASL
    ASL
    ASL                         ; darkness x $10
    STA level
    LDA colours,X
    CMP #$0F
    BEQ .store                  ; black stays black
    SEC
    SBC level
    BCS .store                  ; still a colour
    LDA #$0F                    ; too dark: black
.store:
    STA pal_buffer,X
    DEX
    BPL .colour
    JMP main

; The vertical blank interrupt: the 32 palette bytes (about 300 cycles), then the scroll.
nmi:
    PHA
    TXA
    PHA
    LDA #$3F
    STA PPUADDR
    LDA #$00
    STA PPUADDR
    LDX #0
.palette:
    LDA pal_buffer,X
    STA PPUDATA
    INX
    CPX #32
    BNE .palette
    ; Leaving PPUADDR at $3Fxx while rendering is off would show that colour on the screen
    ; (rendering is on here, but resetting the address is a good habit); the scroll writes
    ; below replace it anyway.
    LDA #$00
    STA PPUADDR
    STA PPUADDR
    STA PPUSCROLL
    STA PPUSCROLL
    INC frame
    PLA
    TAX
    PLA
irq:
    RTI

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

texts:
    text  2,  3, "PALETTE: FADES AND CYCLING"
    text 24,  8, "THIS LINE FADES"
    text 26,  4, "ONLY THE COLOURS CHANGE"
    .db 0

stripe_tiles:                   ; the tile of each stripe: colours 1, 2, 3, 1, 2, 3, 1, 2
    .db $80, $81, $82, $80, $81, $82, $80, $81

attribute_rows:                 ; one byte per 4 tile rows: palettes of the 16x16 areas
    .db %11110000               ; rows 0-1 palette 0, rows 2-3 palette 3 (the title)
    .db %01010000               ; rows 4-5 palette 0, rows 6-7 palette 1 (stripe 0)
    .db %01010101               ; stripes 1, 2: palette 1
    .db %10101010               ; stripes 3, 4: palette 2
    .db %01011010               ; stripe 5: palette 2, stripe 6: palette 1
    .db %00000101               ; stripe 7: palette 1
    .db %11110000               ; row 24 palette 0 (fading), row 26 palette 3
    .db %00000000

; Darkness of the fading line over 32 steps of 4 frames
text_fade:
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
    .db 1, 2, 3, 4, 4, 4, 4, 4, 4, 3, 2, 1, 0, 0, 0, 0

rainbow_start:
    .db $16, $27, $28, $2A, $21, $14 ; red, orange, yellow, green, blue, purple

palettes:
    .db $0F, $30, $10, $00      ; background 0: the fading line
    .db $0F, $16, $27, $28      ; background 1: three rainbow colours (cycled)
    .db $0F, $2A, $21, $14      ; background 2: the other three (cycled)
    .db $0F, $30, $10, $00      ; background 3: white text, fades only with the screen
    .db $0F, $30, $10, $00      ; sprite palettes (unused)
    .db $0F, $30, $10, $00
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

.goto $03A0                   ; tile $3A = ':'
    glyph $00,$30,$30,$00,$30,$30,$00,$00   ; :
.goto $0410                   ; tile $41 = 'A'
    glyph $38,$44,$44,$7C,$44,$44,$44,$00   ; A
.goto $0430                   ; tile $43 = 'C'
    glyph $38,$44,$40,$40,$40,$44,$38,$00   ; C
    glyph $70,$48,$44,$44,$44,$48,$70,$00   ; D
    glyph $7C,$40,$40,$78,$40,$40,$7C,$00   ; E
    glyph $7C,$40,$40,$78,$40,$40,$40,$00   ; F
    glyph $38,$44,$40,$5C,$44,$44,$3C,$00   ; G
    glyph $44,$44,$44,$7C,$44,$44,$44,$00   ; H
    glyph $38,$10,$10,$10,$10,$10,$38,$00   ; I
.goto $04C0                   ; tile $4C = 'L'
    glyph $40,$40,$40,$40,$40,$40,$7C,$00   ; L
.goto $04E0                   ; tile $4E = 'N'
    glyph $44,$44,$64,$54,$4C,$44,$44,$00   ; N
    glyph $38,$44,$44,$44,$44,$44,$38,$00   ; O
    glyph $78,$44,$44,$78,$40,$40,$40,$00   ; P
.goto $0520                   ; tile $52 = 'R'
    glyph $78,$44,$44,$78,$50,$48,$44,$00   ; R
    glyph $3C,$40,$40,$38,$04,$04,$78,$00   ; S
    glyph $7C,$10,$10,$10,$10,$10,$10,$00   ; T
    glyph $44,$44,$44,$44,$44,$44,$38,$00   ; U
.goto $0590                   ; tile $59 = 'Y'
    glyph $44,$44,$28,$10,$10,$10,$10,$00   ; Y

.goto $0800                   ; tile $80
; tile $80: solid colour 1
;   11111111
;   11111111
;   11111111
;   11111111
;   11111111
;   11111111
;   11111111
;   11111111
    .db $FF,$FF,$FF,$FF,$FF,$FF,$FF,$FF   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
; tile $81: solid colour 2
;   22222222
;   22222222
;   22222222
;   22222222
;   22222222
;   22222222
;   22222222
;   22222222
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 0
    .db $FF,$FF,$FF,$FF,$FF,$FF,$FF,$FF   ; plane 1
; tile $82: solid colour 3
;   33333333
;   33333333
;   33333333
;   33333333
;   33333333
;   33333333
;   33333333
;   33333333
    .db $FF,$FF,$FF,$FF,$FF,$FF,$FF,$FF   ; plane 0
    .db $FF,$FF,$FF,$FF,$FF,$FF,$FF,$FF   ; plane 1
