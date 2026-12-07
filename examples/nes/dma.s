; DMA: 64 bouncing balls, the whole sprite table sent to the PPU by OAM DMA every frame.
; The program moves all 64 sprites in a 256-byte copy of the sprite memory at $0200; in the
; vertical blank one write of the page number ($02) to OAMDMA ($4014) makes the 2A03 copy the
; whole page into the PPU's OAM in 513 CPU cycles, with the CPU halted meanwhile.
;
;   necro -t nes -o dma.nes examples/nes/dma.s

.cartridge
.cartridge_prg_roms 1           ; 16 KiB of program at $C000
.cartridge_chr_roms 1           ; 8 KiB of tiles

.org $C000

; Why DMA? The other way into OAM is OAMADDR ($2003) and OAMDATA ($2004): set the address,
; then one write per byte. Even unrolled (LDA abs + STA $2004: 8 cycles a byte) 256 bytes
; take over 2000 cycles: nearly the whole vertical blank (2273 cycles), with nothing left for the
; nametables or the palette. OAMDATA writes outside the vertical blank are not safe either:
; while the PPU renders, it is using OAM itself and the writes go astray. And OAM is dynamic
; memory that can lose its contents, so games rewrite all of it every frame anyway.
; Sprite DMA is the only DMA the CPU side offers (the DMC's sample fetches are the other user
; of the same circuit); copies to VRAM always go through PPUDATA.

ptr     = $00                   ; pointer for draw_text
frame   = $02                   ; incremented by the NMI
oam     = $0200                 ; the page OAMDMA copies: 64 sprites x 4 bytes (Y, tile, attr, X)
ball_x  = $0300                 ; 64 bytes each: positions and speeds (signed) of the balls
ball_y  = $0340
ball_dx = $0380
ball_dy = $03C0

TOP    = 48                     ; the balls bounce in Y 48-215 and X 0-247
BOTTOM = 216
RIGHT  = 248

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

    ; ---- starting positions and speeds spread from the ball number i
    LDX #63
.ball:
    TXA
    STA ptr                     ; i
    ASL
    ADC ptr                     ; i * 3 (no carry: i < 64)
    ADC #8                      ; (and none here)
    STA ball_x,X                ; X = 8 + i * 3
    LDA ptr
    ASL
    ASL
    ASL
    CLC
    ADC ptr                     ; i * 9
    ASL
    ASL
    CLC
    ADC ptr                     ; i * 37: only its low 7 bits matter
    AND #127
    CLC
    ADC #TOP + 16               ; Y = 64-191
    STA ball_y,X
    TXA
    AND #3
    TAY
    LDA speeds,Y                ; dx: from bits 1-0 of i
    STA ball_dx,X
    TXA
    LSR
    LSR
    AND #3
    TAY
    LDA speeds,Y                ; dy: from bits 3-2
    STA ball_dy,X
    DEX
    BPL .ball
    LDX #63                     ; tile and attributes never change: write them once
.attr:
    TXA
    ASL
    ASL
    TAY                         ; Y = X * 4: the ball's OAM entry
    LDA #$80
    STA oam+1,Y                 ; tile
    TXA
    AND #3
    STA oam+2,Y                 ; attributes: palette 0-3, four colours of balls
    DEX
    BPL .attr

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

    LDX #63
.move:
    LDA ball_x,X                ; X += dx; off the edge (< 0 wraps to 255): bounce
    CLC
    ADC ball_dx,X
    CMP #RIGHT
    BCC .x_ok
    JSR bounce_x
.x_ok:
    STA ball_x,X
    LDA ball_y,X                ; Y += dy, bouncing at the top and the bottom
    CLC
    ADC ball_dy,X
    CMP #TOP
    BCC .y_bounce
    CMP #BOTTOM
    BCC .y_ok
.y_bounce:
    JSR bounce_y
.y_ok:
    STA ball_y,X
    TXA                         ; write the new position to the OAM copy
    ASL
    ASL
    TAY
    LDA ball_y,X
    STA oam+0,Y
    LDA ball_x,X
    STA oam+3,Y
    DEX
    BPL .move
    JMP main

; Reverses ball X's horizontal speed and returns its previous X position in A.
bounce_x:
    LDA ball_dx,X
    EOR #$FF
    CLC
    ADC #1
    STA ball_dx,X
    LDA ball_x,X
    RTS

; The same, vertically.
bounce_y:
    LDA ball_dy,X
    EOR #$FF
    CLC
    ADC #1
    STA ball_dy,X
    LDA ball_y,X
    RTS

; The vertical blank interrupt.
nmi:
    PHA
    LDA #0
    STA OAMADDR                 ; DMA writes from OAM address 0 up (keep it 0)
    LDA #>oam
    STA OAMDMA                  ; $02: copy $0200-$02FF into OAM; the CPU waits 513 cycles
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

speeds:
    .db -2, -1, 1, 2

texts:
    text  2,  4, "DMA: 64 SPRITES WITH ONE"
    text  4,  4, "WRITE TO OAMDMA ($4014)"
    .db 0

palettes:
    .db $0F, $30, $10, $00      ; background 0: white text
    .db $0F, $30, $10, $00
    .db $0F, $30, $10, $00
    .db $0F, $30, $10, $00
    .db $0F, $16, $36, $06      ; sprite 0: red balls (body, shine, shade)
    .db $0F, $28, $38, $18      ; sprite 1: yellow
    .db $0F, $2A, $3A, $0A      ; sprite 2: green
    .db $0F, $21, $31, $11      ; sprite 3: blue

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
.goto $0280                   ; tile $28 = '('
    glyph $08,$10,$20,$20,$20,$10,$08,$00   ; (
    glyph $20,$10,$08,$08,$08,$10,$20,$00   ; )
.goto $0300                   ; tile $30 = '0'
    glyph $38,$44,$4C,$54,$64,$44,$38,$00   ; 0
    glyph $10,$30,$10,$10,$10,$10,$38,$00   ; 1
.goto $0340                   ; tile $34 = '4'
    glyph $08,$18,$28,$48,$7C,$08,$08,$00   ; 4
.goto $0360                   ; tile $36 = '6'
    glyph $18,$20,$40,$78,$44,$44,$38,$00   ; 6
.goto $03A0                   ; tile $3A = ':'
    glyph $00,$30,$30,$00,$30,$30,$00,$00   ; :
.goto $0410                   ; tile $41 = 'A'
    glyph $38,$44,$44,$7C,$44,$44,$44,$00   ; A
.goto $0440                   ; tile $44 = 'D'
    glyph $70,$48,$44,$44,$44,$48,$70,$00   ; D
    glyph $7C,$40,$40,$78,$40,$40,$7C,$00   ; E
.goto $0480                   ; tile $48 = 'H'
    glyph $44,$44,$44,$7C,$44,$44,$44,$00   ; H
    glyph $38,$10,$10,$10,$10,$10,$38,$00   ; I
.goto $04D0                   ; tile $4D = 'M'
    glyph $44,$6C,$54,$54,$44,$44,$44,$00   ; M
    glyph $44,$44,$64,$54,$4C,$44,$44,$00   ; N
    glyph $38,$44,$44,$44,$44,$44,$38,$00   ; O
    glyph $78,$44,$44,$78,$40,$40,$40,$00   ; P
.goto $0520                   ; tile $52 = 'R'
    glyph $78,$44,$44,$78,$50,$48,$44,$00   ; R
    glyph $3C,$40,$40,$38,$04,$04,$78,$00   ; S
    glyph $7C,$10,$10,$10,$10,$10,$10,$00   ; T
.goto $0570                   ; tile $57 = 'W'
    glyph $44,$44,$44,$54,$54,$54,$28,$00   ; W

.goto $0800                   ; tile $80
; tile $80: a ball (colour 1 body, 2 shine, 3 shade)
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
