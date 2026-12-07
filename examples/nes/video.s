; Video: a title screen drawn with background tiles, four palettes and the attribute table.
; Loads the 32 palette entries and fills nametable 0 through the PPU's address and data ports
; ($2006/$2007), colours each 16x16 area with the attribute table, then turns on rendering.
; The tiles (a font, colour swatches, bricks and grass) are in the cartridge's CHR ROM.
;
;   necro -t nes -o video.nes examples/nes/video.s

; ----------------------------------------------------------------------------------------------
; The iNES header: 1 x 16 KiB of program (PRG) ROM, 1 x 8 KiB of tile (CHR) ROM, mapper 0 (NROM).
; The header is not in the CPU's address space: code starts where .org says.
; ----------------------------------------------------------------------------------------------
.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

; The 16 KiB PRG ROM is seen at $C000-$FFFF (and mirrored at $8000).
.org $C000

ptr = $00                       ; zero page pointer used by draw_text

; A string for draw_text: the nametable address of its first character, high byte first (the
; order PPUADDR wants), then the characters (tile number = ASCII code), then 0.
.macro text row, col, str
    .db >($2000 + row * 32 + col), <($2000 + row * 32 + col)
    .db str, 0
.endmacro

reset:
    SEI                         ; the NES has no IRQ source we want: mask them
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
    ; power on: wait for two vertical blanks (bit 7 of PPUSTATUS) before talking to it.
    BIT PPUSTATUS               ; reading PPUSTATUS clears a stale vblank flag
.vblank1:
    BIT PPUSTATUS               ; BIT copies bit 7 into N
    BPL .vblank1
.vblank2:
    BIT PPUSTATUS
    BPL .vblank2

    ; ---- palettes: 32 bytes at PPU $3F00 (4 background palettes, then 4 sprite palettes)
    LDA #$3F
    STA PPUADDR                 ; PPUADDR takes the high byte first...
    LDA #$00
    STA PPUADDR                 ; ...then the low byte
    LDX #0
.palette:
    LDA palettes,X
    STA PPUDATA                 ; each write advances the PPU address by 1 (PPUCTRL bit 2 = 0)
    INX
    CPX #32
    BNE .palette

    ; ---- nametable 0 ($2000-$23BF): 32x30 tile numbers; clear it to tile 0 (blank)
    LDA #$20
    STA PPUADDR
    LDA #$00
    STA PPUADDR
    LDX #0
    LDY #4                      ; 4 x 256 = 1024 bytes: the tiles and the attribute table
.clear:
    STA PPUDATA
    INX
    BNE .clear
    DEY
    BNE .clear

    ; ---- text
    LDA #<texts
    STA ptr
    LDA #>texts
    STA ptr+1
    JSR draw_text

    ; ---- colour swatches: 2x2 tiles of colours 1, 2 and 3 on rows 12, 14, 16 and 18
    LDX #12                     ; tile row
.swatch_row:
    JSR set_row_col18           ; PPU address of (row X, column 18)
    JSR draw_swatches
    INX                         ; second tile row of the 2x2 squares
    JSR set_row_col18
    JSR draw_swatches
    INX
    CPX #20
    BNE .swatch_row

    ; ---- the ground: a row of grass (row 24), a row of earth (25) and four of bricks (26-29)
    LDA #$23
    STA PPUADDR
    LDA #$00                    ; $2000 + 24 * 32 = $2300
    STA PPUADDR
    LDA #$84                    ; grass
    JSR fill_row
    LDA #$85                    ; earth
    JSR fill_row
    LDY #4
.bricks:
    LDA #$83
    JSR fill_row
    DEY
    BNE .bricks

    ; ---- attribute table ($23C0-$23FF): one byte per 32x32 pixels (4x4 tiles), two bits per
    ; 16x16 quarter: bits 1-0 top left, 3-2 top right, 5-4 bottom left, 7-6 bottom right.
    LDA #$23
    STA PPUADDR
    LDA #$C0
    STA PPUADDR
    LDX #0
.attributes:
    LDA attribute_rows,X        ; the same byte across each row of 8 (the screen is 8 wide)
    LDY #8
.attr_byte:
    STA PPUDATA
    DEY
    BNE .attr_byte
    INX
    CPX #8
    BNE .attributes

    ; ---- the scroll: PPUADDR and PPUSCROLL share the PPU's address register, so after using
    ; PPUADDR set the scroll back to (0, 0) or the picture starts at a random place.
    BIT PPUSTATUS               ; resets the first/second write latch
    LDA #0
    STA PPUSCROLL               ; X
    STA PPUSCROLL               ; Y

    ; ---- turn the picture on, during a vertical blank so the first frame is whole
.vblank3:
    BIT PPUSTATUS
    BPL .vblank3
    LDA #%00000000              ; NMI off, background tiles at $0000, nametable 0
    STA PPUCTRL
    LDA #%00001010              ; show the background, including the leftmost 8 pixels
    STA PPUMASK

forever:
    JMP forever                 ; the PPU keeps drawing the nametable by itself

; Sets the PPU address to tile row X, column 18: $2000 + X * 32 + 18.
set_row_col18:
    TXA
    LSR
    LSR
    LSR                         ; X * 32 / 256: the high byte offset
    CLC
    ADC #$20
    STA PPUADDR
    TXA
    ASL
    ASL
    ASL
    ASL
    ASL                         ; (X * 32) & 255
    CLC
    ADC #18
    STA PPUADDR
    RTS

; Writes tiles $80 $80 $81 $81 $82 $82: one row of the three 16x16 swatches.
draw_swatches:
    LDA #$80
    LDY #3
.swatch:
    STA PPUDATA
    STA PPUDATA
    CLC
    ADC #1
    DEY
    BNE .swatch
    RTS

; Writes A into the 32 tiles of a row.
fill_row:
    LDX #32
.tile:
    STA PPUDATA
    DEX
    BNE .tile
    RTS

; Writes a list of strings (see the text macro), ended by a 0 byte.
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
    INY                         ; skip the 0 and move the pointer past the string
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
    text  4, 10, "HELLO, NES!"
    text  7,  4, "MADE WITH NECROASSEMBLER"
    text  9,  4, "THE PPU DRAWS 32X30 TILES"
    text 12,  6, "PALETTE 0"
    text 14,  6, "PALETTE 1"
    text 16,  6, "PALETTE 2"
    text 18,  6, "PALETTE 3"
    text 21,  4, "4 PALETTES OF 3 COLOURS"
    .db 0

; Colour numbers of the NES master palette: $x0-$xF hue, $0x-$3x brightness; $0F is black.
; Colour 0 of every palette is the shared backdrop ($3F00): here a dark blue.
palettes:
    .db $01, $30, $10, $00      ; background 0: white, light grey, grey (text)
    .db $01, $27, $16, $07      ; background 1: orange, red, brown (bricks)
    .db $01, $2A, $1A, $0A      ; background 2: three greens (grass)
    .db $01, $28, $21, $11      ; background 3: yellow, sky blue, blue (title)
    .db $01, $30, $10, $00      ; sprite palettes, unused here
    .db $01, $30, $10, $00
    .db $01, $30, $10, $00
    .db $01, $30, $10, $00

; One attribute byte for each row of 32x32 pixel blocks.
attribute_rows:
    .db $00                     ; rows 0-3
    .db $0F                     ; rows 4-5 palette 3 (the title), rows 6-7 palette 0
    .db $00                     ; rows 8-11
    .db $50                     ; rows 12-13 palette 0, rows 14-15 palette 1
    .db $FA                     ; rows 16-17 palette 2, rows 18-19 palette 3
    .db $00                     ; rows 20-23
    .db $5A                     ; rows 24-25 palette 2 (grass), rows 26-27 palette 1 (bricks)
    .db $05                     ; rows 28-29 palette 1 (the other half is below the screen)

; ----------------------------------------------------------------------------------------------
; Interrupt vectors at the top of the CPU's address space: NMI, reset, IRQ/BRK.
; ----------------------------------------------------------------------------------------------
nmi:
irq:
    RTI

.goto $FFFA
    .dw nmi, reset, irq

; ----------------------------------------------------------------------------------------------
; CHR ROM: 8 KiB of tiles, 16 bytes each. A tile is 8x8 pixels of 2 bits: the first 8 bytes are
; bit 0 of each row (left pixel = bit 7), the next 8 bytes bit 1. The 2 bits pick a colour of
; the palette chosen by the attribute table (0 = backdrop / transparent).
; Tile numbers $20-$5A hold the font, so a character's tile is its ASCII code.
; ----------------------------------------------------------------------------------------------
.org $0000 $1FFF

; A font glyph: one bit plane drawn in colour 1, the second plane all zeros.
.macro glyph r0, r1, r2, r3, r4, r5, r6, r7
    .db r0, r1, r2, r3, r4, r5, r6, r7
    .db 0, 0, 0, 0, 0, 0, 0, 0
.endmacro

.goto $0210                   ; tile $21 = '!'
    glyph $10,$10,$10,$10,$10,$00,$10,$00   ; !
.goto $02C0                   ; tile $2C = ','
    glyph $00,$00,$00,$00,$30,$10,$20,$00   ; ,
.goto $0300                   ; tile $30 = '0'
    glyph $38,$44,$4C,$54,$64,$44,$38,$00   ; 0
    glyph $10,$30,$10,$10,$10,$10,$38,$00   ; 1
    glyph $38,$44,$04,$18,$20,$40,$7C,$00   ; 2
    glyph $7C,$08,$10,$08,$04,$44,$38,$00   ; 3
    glyph $08,$18,$28,$48,$7C,$08,$08,$00   ; 4
.goto $0410                   ; tile $41 = 'A'
    glyph $38,$44,$44,$7C,$44,$44,$44,$00   ; A
    glyph $78,$44,$44,$78,$44,$44,$78,$00   ; B
    glyph $38,$44,$40,$40,$40,$44,$38,$00   ; C
    glyph $70,$48,$44,$44,$44,$48,$70,$00   ; D
    glyph $7C,$40,$40,$78,$40,$40,$7C,$00   ; E
    glyph $7C,$40,$40,$78,$40,$40,$40,$00   ; F
.goto $0480                   ; tile $48 = 'H'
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
.goto $0570                   ; tile $57 = 'W'
    glyph $44,$44,$44,$54,$54,$54,$28,$00   ; W
    glyph $44,$44,$28,$10,$28,$44,$44,$00   ; X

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
; tile $83: brick
;   33333333
;   11113111
;   22223222
;   22223222
;   33333333
;   31111111
;   32222222
;   32222222
    .db $FF,$FF,$08,$08,$FF,$FF,$80,$80   ; plane 0
    .db $FF,$08,$FF,$FF,$FF,$80,$FF,$FF   ; plane 1
; tile $84: grass
;   ..1.....
;   ..1..1..
;   .11..1.1
;   .121.111
;   12211212
;   22222222
;   22322232
;   22222222
    .db $20,$24,$65,$57,$9A,$00,$22,$00   ; plane 0
    .db $00,$00,$00,$20,$65,$FF,$FF,$FF   ; plane 1
; tile $85: earth
;   22222222
;   22322222
;   22222232
;   22222222
;   23222222
;   22222322
;   22222222
;   22232222
    .db $00,$20,$02,$00,$40,$04,$00,$10   ; plane 0
    .db $FF,$FF,$FF,$FF,$FF,$FF,$FF,$FF   ; plane 1
