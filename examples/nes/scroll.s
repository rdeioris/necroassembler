; Scroll: a wall of coloured blocks scrolls diagonally, smoothly, on both axes.
; The PPU scroll register (PPUSCROLL, $2005) sets the pixel offset of the background; bits 0-1
; of PPUCTRL ($2000) pick the starting nametable, which works as bit 8 of the X and Y scroll.
; With vertical mirroring nametables 0 and 1 sit side by side: a 512x240 pixel plane that wraps.
;
;   necro -t nes -o scroll.nes examples/nes/scroll.s

.cartridge
.cartridge_prg_roms 1           ; 16 KiB of program at $C000
.cartridge_chr_roms 1           ; 8 KiB of tiles
.cartridge_mirroring 1          ; vertical: $2000 and $2400 are different, $2800 mirrors $2000

.org $C000

ptr      = $00                  ; pointer for draw_text
frame    = $02                  ; incremented by the NMI
scroll_x = $03                  ; 9-bit X scroll: low byte...
scroll_xh = $04                 ; ...and bit 8 (the nametable)
scroll_y = $05                  ; Y scroll, 0-239
tmp      = $06
oam      = $0200                ; sprite table copy (unused here, cleared by the start-up code)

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
    LDA #$20                    ; nametable 0 at PPU $2000
    LDX #0                      ; its attributes start with palette 0
    JSR fill_nametable
    LDA #$24                    ; nametable 1 at PPU $2400
    LDX #2                      ; its attributes start with palette 2
    JSR fill_nametable
    LDA #<texts
    STA ptr
    LDA #>texts
    STA ptr+1
    JSR draw_text

    LDA #%10000000              ; NMI on (the NMI sets the scroll every frame)
    STA PPUCTRL
    LDA #%00001010              ; show the background, also in the leftmost 8 pixels
    STA PPUMASK

main:
    LDA frame
.wait:
    CMP frame                   ; wait for the NMI: one step per frame
    BEQ .wait

    INC scroll_x                ; X: one pixel a frame, 0-511
    BNE .y
    LDA scroll_xh
    EOR #1                      ; past 255: switch to the other nametable
    STA scroll_xh
.y:
    INC scroll_y                ; Y: one pixel a frame, 0-239
    LDA scroll_y
    CMP #240                    ; a nametable is 240 lines high: Y scrolls 240-255 would show
    BCC main                    ; the attribute table as tiles, so wrap at 240
    LDA #0
    STA scroll_y
    JMP main

; The vertical blank interrupt: set the scroll for the next frame. PPUSCROLL and PPUADDR share
; the PPU's internal address, so the scroll must be written after any other PPU access.
nmi:
    PHA
    LDA scroll_xh               ; bit 0: horizontal nametable; bit 1 (vertical) stays 0
    ORA #%10000000              ; keep the NMI on
    STA PPUCTRL
    BIT PPUSTATUS               ; make the next PPUSCROLL write the first (X) one
    LDA scroll_x
    STA PPUSCROLL               ; first write: X
    LDA scroll_y
    STA PPUSCROLL               ; second write: Y
    INC frame
    PLA
irq:
    RTI

; Fills the nametable at PPU address A*256 with 16x16 blocks (tiles $80-$83) and its attribute
; table with diagonal stripes of the four palettes, starting at palette X.
fill_nametable:
    STA PPUADDR
    LDA #0
    STA PPUADDR
    STX tmp
    LDY #0                      ; tile row
.row:
    TYA
    AND #1
    ASL                         ; even rows: tiles $80/$81, odd rows: $82/$83
    ORA #$80
    LDX #16                     ; 16 blocks of 2 tiles
.block:
    STA PPUDATA
    ORA #1                      ; right half
    STA PPUDATA
    AND #$FE
    DEX
    BNE .block
    INY
    CPY #30
    BNE .row

    ; attribute table: 8x8 bytes, one per 32x32 pixels (4 blocks); two bits per block:
    ; 1-0 top left, 3-2 top right, 5-4 bottom left, 7-6 bottom right
    LDY #0                      ; byte row
.attr_row:
    LDX #0                      ; byte column
.attr:
    STX tmp+1                   ; palette a = (column + row + start) & 3
    TYA
    CLC
    ADC tmp+1
    ADC tmp
    AND #3
    TAX
    LDA stripes,X               ; the byte with a on the diagonal, a+1 elsewhere
    STA PPUDATA
    LDX tmp+1
    INX
    CPX #8
    BNE .attr
    INY
    CPY #8
    BNE .attr_row
    RTS

; Top left and bottom right blocks in palette a, the other two in a+1 (mod 4).
stripes:
    .db %00010100, %01101001, %10111110, %11000011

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
    text  6, 10, " NAMETABLE 0 "
    text 21,  8, " PPU $2000-$23FF "
    text  6, 42, " NAMETABLE 1 "
    text 21, 40, " PPU $2400-$27FF "
    .db 0

palettes:
    .db $0F, $30, $12, $02      ; background 0: white edge, blue face, dark blue shadow
    .db $0F, $30, $1A, $0A      ; background 1: greens
    .db $0F, $30, $16, $06      ; background 2: reds
    .db $0F, $30, $28, $18      ; background 3: yellows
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

.goto $0240                   ; tile $24 = '$'
    glyph $10,$3C,$50,$38,$14,$78,$10,$00   ; $
.goto $02D0                   ; tile $2D = '-'
    glyph $00,$00,$00,$7C,$00,$00,$00,$00   ; -
.goto $0300                   ; tile $30 = '0'
    glyph $38,$44,$4C,$54,$64,$44,$38,$00   ; 0
    glyph $10,$30,$10,$10,$10,$10,$38,$00   ; 1
    glyph $38,$44,$04,$18,$20,$40,$7C,$00   ; 2
    glyph $7C,$08,$10,$08,$04,$44,$38,$00   ; 3
    glyph $08,$18,$28,$48,$7C,$08,$08,$00   ; 4
.goto $0370                   ; tile $37 = '7'
    glyph $7C,$04,$08,$10,$20,$20,$20,$00   ; 7
.goto $0410                   ; tile $41 = 'A'
    glyph $38,$44,$44,$7C,$44,$44,$44,$00   ; A
    glyph $78,$44,$44,$78,$44,$44,$78,$00   ; B
.goto $0450                   ; tile $45 = 'E'
    glyph $7C,$40,$40,$78,$40,$40,$7C,$00   ; E
    glyph $7C,$40,$40,$78,$40,$40,$40,$00   ; F
.goto $04C0                   ; tile $4C = 'L'
    glyph $40,$40,$40,$40,$40,$40,$7C,$00   ; L
    glyph $44,$6C,$54,$54,$44,$44,$44,$00   ; M
    glyph $44,$44,$64,$54,$4C,$44,$44,$00   ; N
.goto $0500                   ; tile $50 = 'P'
    glyph $78,$44,$44,$78,$40,$40,$40,$00   ; P
.goto $0540                   ; tile $54 = 'T'
    glyph $7C,$10,$10,$10,$10,$10,$10,$00   ; T
    glyph $44,$44,$44,$44,$44,$44,$38,$00   ; U

.goto $0800                   ; tile $80
; tiles $80-$81: top half of a 16x16 block (colour 1 light edge, 2 face, 3 shadow)
;   1111111111111112
;   1222222222222223
;   1222222222222223
;   1222333333322223
;   1222322222122223
;   1222322222122223
;   1222322222122223
;   1222322222122223
    .db $FF,$80,$80,$8F,$88,$88,$88,$88   ; plane 0
    .db $00,$7F,$7F,$7F,$7F,$7F,$7F,$7F   ; plane 1
    .db $FE,$01,$01,$E1,$21,$21,$21,$21   ; plane 0
    .db $01,$FF,$FF,$FF,$DF,$DF,$DF,$DF   ; plane 1
; tiles $82-$83: its bottom half
;   1222322222122223
;   1222322222122223
;   1222322222122223
;   1222311111122223
;   1222222222222223
;   1222222222222223
;   1222222222222223
;   2333333333333333
    .db $88,$88,$88,$8F,$80,$80,$80,$7F   ; plane 0
    .db $7F,$7F,$7F,$78,$7F,$7F,$7F,$FF   ; plane 1
    .db $21,$21,$21,$E1,$01,$01,$01,$FF   ; plane 0
    .db $DF,$DF,$DF,$1F,$FF,$FF,$FF,$FF   ; plane 1
