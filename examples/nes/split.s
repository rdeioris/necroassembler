; Split: a fixed status bar over a scrolling city, split with the sprite 0 hit.
; The PPU has one scroll position, but it can be changed while the picture is drawn. PPUSTATUS
; bit 6 (sprite 0 hit) is set when an opaque pixel of sprite 0 is drawn over an opaque
; background pixel: sprite 0 hides behind the bottom of the bar, the program waits for the
; flag, then writes the city's horizontal scroll for the rest of the frame.
;
;   necro -t nes -o split.nes examples/nes/split.s

.cartridge
.cartridge_prg_roms 1           ; 16 KiB of program at $C000
.cartridge_chr_roms 1           ; 8 KiB of tiles
.cartridge_mirroring 1          ; vertical: nametables 0 and 1 side by side, 512 pixels wide

.org $C000

ptr       = $00                 ; pointer for draw_text
frame     = $02                 ; incremented by the NMI
scroll_x  = $03                 ; the city's 9-bit X scroll
scroll_xh = $04
top       = $05                 ; while drawing a column: the roof's row
star      = $06                 ; while drawing a column: a star where this is a multiple of 16
oam       = $0200               ; sprite table copy, sent to the PPU by the NMI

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

    ; ---- the status bar: rows 0-2 of tile $20 (the space: all colour 2), row 3 its edge. In
    ; both nametables: the scroll changes during row 3, which must look the same everywhere.
    LDA #$20
    JSR draw_bar
    LDA #$24
    JSR draw_bar
    LDA #<texts
    STA ptr
    LDA #>texts
    STA ptr+1
    JSR draw_text

    ; ---- the city, rows 4-29 of both nametables, drawn a column at a time: with PPUCTRL bit 2
    ; set, each PPUDATA write moves the address down a row (+32) instead of right (+1).
    LDA #%00000100
    STA PPUCTRL
    LDX #0                      ; column 0-63 (32-63 are in nametable 1)
.column:
    TXA
    AND #32
    LSR
    LSR
    LSR                         ; 0 or 4
    ORA #$20
    STA PPUADDR                 ; $20 (nametable 0) or $24 (nametable 1)
    TXA
    AND #31
    ORA #$80                    ; row 4: + 4 * 32
    STA PPUADDR
    LDA #26
    SEC
    SBC heights,X
    STA top                     ; the building's top row (26: no building)
    TXA
    STA star
    ASL
    ADC star                    ; column * 3 (carry clear: column < 128)
    ADC #4 * 5                  ; + row * 5, row 4: the stars fall on diagonals
    STA star
    LDY #4                      ; row
.row:
    CPY top
    BCC .sky
    BEQ .roof
    LDA #$80                    ; below the roof: wall and windows
    BNE .put
.roof:
    LDA #$81
    BNE .put
.sky:
    LDA star
    AND #15
    BEQ .star
    LDA #0                      ; empty sky
    BEQ .put
.star:
    LDA #$82
.put:
    STA PPUDATA
    LDA star
    CLC
    ADC #5
    STA star
    INY
    CPY #26
    BNE .row
    LDA #$83                    ; rows 26-29: bricks
    STA PPUDATA
    STA PPUDATA
    STA PPUDATA
    STA PPUDATA
    INX
    CPX #64
    BNE .column

    ; ---- attribute tables of both nametables (PPUDATA back to +1)
    LDA #0
    STA PPUCTRL
    LDA #$23
    JSR write_attributes
    LDA #$27
    JSR write_attributes

    ; ---- sprite 0: a solid square behind the background (attribute bit 5), so it is not seen,
    ; on lines 24-31, the bar's edge. Its hit happens on line 24, the top of the bar's last row,
    ; whose tiles are all alike: changing the scroll there does not show.
    LDA #23                     ; Y - 1: lines 24-31
    STA oam+0
    LDA #$85                    ; solid tile
    STA oam+1
    LDA #%00100000              ; behind the background, palette 0
    STA oam+2
    LDA #128                    ; X
    STA oam+3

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
    CMP frame                   ; the NMI has set the scroll to (0, 0) for the bar
    BEQ .wait
.hit_clear:
    BIT PPUSTATUS               ; BIT: V = bit 6, the sprite 0 hit. It stays set from the
    BVS .hit_clear              ; last frame until the end of the vertical blank
.hit:
    BIT PPUSTATUS
    BVC .hit                    ; now the PPU is on line 24

    ; The city's scroll. Mid-frame only the horizontal part takes effect (the PPU copies it at
    ; the end of the line); the vertical scroll is only reloaded at the start of a frame.
    LDA scroll_xh
    ORA #%10000000              ; nametable bit 0 = bit 8 of X; NMI stays on
    STA PPUCTRL
    LDA scroll_x
    STA PPUSCROLL               ; X
    LDA #0
    STA PPUSCROLL               ; Y (ignored until the next frame)

    INC scroll_x                ; one pixel a frame, wrapping at 512
    BNE main
    LDA scroll_xh
    EOR #1
    STA scroll_xh
    JMP main

; Fills rows 0-3 of the nametable at PPU address A*256 with the bar.
draw_bar:
    STA PPUADDR
    LDA #$00
    STA PPUADDR
    LDA #$20
    LDX #96
.bar:
    STA PPUDATA
    DEX
    BNE .bar
    LDA #$84
    LDX #32
.edge:
    STA PPUDATA
    DEX
    BNE .edge
    RTS

; Writes an attribute table at PPU address A*256 + $C0 from attribute_rows.
write_attributes:
    STA PPUADDR
    LDA #$C0
    STA PPUADDR
    LDX #0
.row:
    LDA attribute_rows,X
    LDY #8
.byte:
    STA PPUDATA
    DEY
    BNE .byte
    INX
    CPX #8
    BNE .row
    RTS

; The vertical blank interrupt: sprites, then the scroll for the top of the next frame.
nmi:
    PHA
    LDA #0
    STA OAMADDR
    LDA #>oam
    STA OAMDMA
    LDA #%10000000              ; nametable 0
    STA PPUCTRL
    LDA #0
    STA PPUSCROLL               ; the bar does not scroll
    STA PPUSCROLL
    INC frame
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
    text  1,  4, "STATUS BAR: SPRITE 0 HIT"
    text  2,  5, "THE CITY SCROLLS BELOW"
    .db 0

; Height of the building in each of the 64 columns, in tiles (0: none)
heights:
    .db  6,  6,  6,  0, 12, 12,  0,  7,  7,  7,  7,  0,  0,  5,  5,  5
    .db  0,  0, 13, 13,  0, 14, 14, 14, 14, 13, 13,  7,  7,  0, 10, 10
    .db 10,  0,  8,  8,  8,  8,  6,  6,  6,  6,  0,  5,  5,  5, 13, 13
    .db  0, 14, 14, 14, 11, 11, 11,  9,  9,  9,  0,  7,  7,  7,  7,  0

attribute_rows:
    .db $00                     ; rows 0-3: palette 0 (the bar)
    .db $55, $55, $55, $55, $55 ; rows 4-23: palette 1 (buildings, stars)
    .db $A5                     ; rows 24-25 palette 1, 26-27 palette 2 (bricks)
    .db $AA                     ; rows 28-29 palette 2

palettes:
    .db $02, $28, $0F, $30      ; background 0: the bar: yellow edge, black, white letters
    .db $02, $00, $28, $0F      ; background 1: grey walls, lit windows and stars, dark windows
    .db $02, $27, $16, $07      ; background 2: bricks
    .db $02, $30, $10, $00
    .db $02, $0F, $0F, $0F      ; sprite 0 (hidden behind the bar)
    .db $02, $30, $10, $00
    .db $02, $30, $10, $00
    .db $02, $30, $10, $00

.goto $FFFA
    .dw nmi, reset, irq

; ----------------------------------------------------------------------------------------------
; CHR ROM: 8 KiB of tiles, 16 bytes each: 8 bytes of bit 0 of each row (left pixel = bit 7),
; then 8 bytes of bit 1. Tiles $20-$5A are the font, so a character's tile is its ASCII code.
; ----------------------------------------------------------------------------------------------
.org $0000 $1FFF

; A font glyph for the bar: bit plane 1 all ones, so the letter is colour 3 on colour 2.
.macro glyph r0, r1, r2, r3, r4, r5, r6, r7
    .db r0, r1, r2, r3, r4, r5, r6, r7
    .db $FF, $FF, $FF, $FF, $FF, $FF, $FF, $FF
.endmacro

.goto $0200                   ; tile $20 = ' '
    glyph $00,$00,$00,$00,$00,$00,$00,$00   ;  
.goto $0300                   ; tile $30 = '0'
    glyph $38,$44,$4C,$54,$64,$44,$38,$00   ; 0
.goto $03A0                   ; tile $3A = ':'
    glyph $00,$30,$30,$00,$30,$30,$00,$00   ; :
.goto $0410                   ; tile $41 = 'A'
    glyph $38,$44,$44,$7C,$44,$44,$44,$00   ; A
    glyph $78,$44,$44,$78,$44,$44,$78,$00   ; B
    glyph $38,$44,$40,$40,$40,$44,$38,$00   ; C
.goto $0450                   ; tile $45 = 'E'
    glyph $7C,$40,$40,$78,$40,$40,$7C,$00   ; E
.goto $0480                   ; tile $48 = 'H'
    glyph $44,$44,$44,$7C,$44,$44,$44,$00   ; H
    glyph $38,$10,$10,$10,$10,$10,$38,$00   ; I
.goto $04C0                   ; tile $4C = 'L'
    glyph $40,$40,$40,$40,$40,$40,$7C,$00   ; L
.goto $04F0                   ; tile $4F = 'O'
    glyph $38,$44,$44,$44,$44,$44,$38,$00   ; O
    glyph $78,$44,$44,$78,$40,$40,$40,$00   ; P
.goto $0520                   ; tile $52 = 'R'
    glyph $78,$44,$44,$78,$50,$48,$44,$00   ; R
    glyph $3C,$40,$40,$38,$04,$04,$78,$00   ; S
    glyph $7C,$10,$10,$10,$10,$10,$10,$00   ; T
    glyph $44,$44,$44,$44,$44,$44,$38,$00   ; U
.goto $0570                   ; tile $57 = 'W'
    glyph $44,$44,$44,$54,$54,$54,$28,$00   ; W
.goto $0590                   ; tile $59 = 'Y'
    glyph $44,$44,$28,$10,$10,$10,$10,$00   ; Y

.goto $0800                   ; tile $80
; tile $80: a wall with windows (colour 1 wall, 2 lit window, 3 dark window)
;   11111111
;   12211331
;   12211331
;   12211331
;   11111111
;   13311221
;   13311221
;   13311221
    .db $FF,$9F,$9F,$9F,$FF,$F9,$F9,$F9   ; plane 0
    .db $00,$66,$66,$66,$00,$66,$66,$66   ; plane 1
; tile $81: a roof
;   ........
;   33333333
;   31111113
;   11111111
;   11111111
;   12211331
;   12211331
;   11111111
    .db $00,$FF,$FF,$FF,$FF,$9F,$9F,$FF   ; plane 0
    .db $00,$FF,$81,$00,$00,$66,$66,$00   ; plane 1
; tile $82: a star
;   ........
;   ........
;   ...2....
;   ..222...
;   ...2....
;   ........
;   ........
;   ........
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 0
    .db $00,$00,$10,$38,$10,$00,$00,$00   ; plane 1
; tile $83: bricks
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
; tile $84: the bottom edge of the status bar
;   22222222
;   22222222
;   22222222
;   22222222
;   22222222
;   11111111
;   11111111
;   22222222
    .db $00,$00,$00,$00,$00,$FF,$FF,$00   ; plane 0
    .db $FF,$FF,$FF,$FF,$FF,$00,$00,$FF   ; plane 1
; tile $85: solid colour 1, for sprite 0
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
