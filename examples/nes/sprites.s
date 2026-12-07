; Sprites: four ghosts float across the screen, each animated over four frames.
; Each ghost is 16x16 pixels made of four 8x8 hardware sprites. The program builds the 256-byte
; sprite table (OAM) in RAM at $0200 every frame and the NMI copies it to the PPU with OAMDMA.
; Facing left uses the sprites' horizontal flip bit, and each ghost has its own sprite palette.
;
;   necro -t nes -o sprites.nes examples/nes/sprites.s

.cartridge
.cartridge_prg_roms 1           ; 16 KiB of program at $C000
.cartridge_chr_roms 1           ; 8 KiB of tiles

.org $C000

ptr     = $00                   ; pointer for draw_text
frame   = $02                   ; counts frames, incremented by the NMI
gi      = $03                   ; ghost being drawn
py      = $04                   ; sprite position and attributes for put_sprite
px      = $05
attr    = $06
swap    = $07                   ; 1 when the ghost faces left: left and right tiles swap
skirt   = $08                   ; first tile of the skirt's current animation frame
gx      = $10                   ; 4 bytes: X position of each ghost
gdir    = $14                   ; 4 bytes: 0 moving right, 1 moving left
oam     = $0200                 ; the RAM copy of OAM: 64 sprites x 4 bytes

; One sprite in OAM is 4 bytes:
;   +0 Y position minus 1 (the sprite appears one line below it); $EF-$FF hide it
;   +1 tile number
;   +2 attributes: bit 7 flip vertically, 6 flip horizontally, 5 behind the background,
;      1-0 sprite palette (4-7 of the 8 palettes)
;   +3 X position

; A string for draw_text: the nametable address of its first character, high byte first (the
; order PPUADDR wants), then the characters (tile number = ASCII code), then 0.
.macro text row, col, str
    .db >($2000 + row * 32 + col), <($2000 + row * 32 + col)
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

    LDX #3                      ; starting positions and directions
.start:
    LDA start_x,X
    STA gx,X
    LDA start_dir,X
    STA gdir,X
    DEX
    BPL .start

    BIT PPUSTATUS               ; reset the PPUADDR/PPUSCROLL latch...
    LDA #0
    STA PPUSCROLL               ; ...and scroll to (0, 0)
    STA PPUSCROLL
    LDA #%10000000              ; NMI on; background and sprites both use tiles at $0000, 8x8
    STA PPUCTRL
    LDA #%00011110              ; show sprites and background, also in the leftmost 8 pixels
    STA PPUMASK

main:
    LDA frame
.wait:
    CMP frame                   ; the NMI changes frame: one pass of the loop per frame
    BEQ .wait

    LDX #3
.ghosts:
    JSR move_ghost
    JSR draw_ghost
    DEX
    BPL .ghosts
    JMP main

; Moves ghost X by its speed and turns it around at the edges of the screen.
move_ghost:
    LDA gdir,X
    BNE .left
    LDA gx,X
    CLC
    ADC speed,X
    STA gx,X
    CMP #232
    BCC .done
    INC gdir,X                  ; reached the right edge: go left
    RTS
.left:
    LDA gx,X
    SEC
    SBC speed,X
    STA gx,X
    CMP #8
    BCS .done
    DEC gdir,X                  ; reached the left edge: go right
.done:
    RTS

; Writes ghost X's four sprites to OAM entries X*4 to X*4+3. Keeps X.
draw_ghost:
    STX gi
    ; Y: the ghost's row plus a bob from the sine table, each ghost at its own phase
    TXA
    ASL
    ASL
    ASL                         ; X * 8
    CLC
    ADC frame
    AND #31
    TAY
    LDA bob,Y
    CLC
    ADC base_y,X
    STA py
    LDA gx,X
    STA px
    ; the skirt's animation frame changes every 8 frames: tile $92 + 2 * ((frame / 8 + X) & 3)
    LDA frame
    LSR
    LSR
    LSR
    CLC
    ADC gi
    AND #3
    ASL
    CLC
    ADC #$92
    STA skirt
    ; attributes: the ghost's palette, plus horizontal flip when it moves left
    LDA gdir,X
    STA swap
    LSR                         ; bit 0 into the carry...
    LDA #0
    ROR                         ; ...and into bit 7
    LSR                         ; bit 6: horizontal flip
    ORA gi                      ; bits 1-0: sprite palette = ghost number
    STA attr
    ; OAM offset: X * 16
    TXA
    ASL
    ASL
    ASL
    ASL
    TAY
    ; a flipped 16x16 sprite also swaps its two columns of tiles
    LDA #$90                    ; head, left: $90, or $91 when flipped
    CLC
    ADC swap
    JSR put_sprite
    LDA px
    CLC
    ADC #8
    STA px
    LDA #$91                    ; head, right: $91, or $90 when flipped
    SEC
    SBC swap
    JSR put_sprite
    LDA py
    CLC
    ADC #8
    STA py
    LDA skirt                   ; skirt, right
    CLC
    ADC #1
    SEC
    SBC swap
    JSR put_sprite
    LDA px
    SEC
    SBC #8
    STA px
    LDA skirt                   ; skirt, left
    CLC
    ADC swap
    JSR put_sprite
    LDX gi
    RTS

; Writes a sprite with tile A at py, px, attr into oam+Y, and advances Y to the next one.
put_sprite:
    STA oam+1,Y
    LDA py
    STA oam,Y
    LDA attr
    STA oam+2,Y
    LDA px
    STA oam+3,Y
    INY
    INY
    INY
    INY
    RTS

; The vertical blank interrupt: copy the sprite table to the PPU and count the frame.
nmi:
    PHA
    LDA #0
    STA OAMADDR                 ; the DMA writes from OAM address 0
    LDA #>oam
    STA OAMDMA                  ; copies $0200-$02FF into OAM (the CPU waits 513 cycles)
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

texts:
    text  3, 12, "SPRITES"
    text  5,  3, "4 GHOSTS X 4 HARDWARE SPRITES"
    text 24,  5, "LEFT AND RIGHT ARE THE"
    text 26,  5, "SAME TILES, FLIPPED"
    .db 0

start_x:   .db 24, 200, 96, 160
start_dir: .db 0, 1, 0, 1
speed:     .db 1, 2, 1, 2
base_y:    .db 56, 88, 120, 152

; 32 steps of a sine wave, -4 to 4 pixels
bob:
    .db 0, 1, 2, 2, 3, 3, 4, 4, 4, 4, 4, 3, 3, 2, 2, 1
    .db 0, -1, -2, -2, -3, -3, -4, -4, -4, -4, -4, -3, -3, -2, -2, -1

palettes:
    .db $0F, $30, $10, $00      ; background 0: white text on black
    .db $0F, $21, $11, $01      ; background 1: blues (unused)
    .db $0F, $30, $10, $00
    .db $0F, $30, $10, $00
    .db $0F, $16, $30, $12      ; sprite 0: red body, white eyes, blue pupils
    .db $0F, $24, $30, $12      ; sprite 1: pink
    .db $0F, $2C, $30, $12      ; sprite 2: cyan
    .db $0F, $27, $30, $12      ; sprite 3: orange (colour 0 of a sprite palette is transparent)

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
.goto $0340                   ; tile $34 = '4'
    glyph $08,$18,$28,$48,$7C,$08,$08,$00   ; 4
.goto $0410                   ; tile $41 = 'A'
    glyph $38,$44,$44,$7C,$44,$44,$44,$00   ; A
.goto $0440                   ; tile $44 = 'D'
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
.goto $0570                   ; tile $57 = 'W'
    glyph $44,$44,$44,$54,$54,$54,$28,$00   ; W
    glyph $44,$44,$28,$10,$28,$44,$44,$00   ; X

.goto $0900                   ; tile $90
; tiles $90-$91: the ghost's head (left tile, then right tile)
;   ......1111......
;   ....11111111....
;   ...1111111111...
;   ..112211112211..
;   ..122221122221..
;   .11223311223311.
;   .11122111122111.
;   1111111111111111
    .db $03,$0F,$1F,$33,$21,$67,$73,$FF   ; plane 0
    .db $00,$00,$00,$0C,$1E,$1E,$0C,$00   ; plane 1
    .db $C0,$F0,$F8,$CC,$84,$9E,$CE,$FF   ; plane 0
    .db $00,$00,$00,$30,$78,$78,$30,$00   ; plane 1
; tiles $92-$93: its skirt, animation frame 0
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   111.111.111.111.
;   11..11..11..11..
    .db $FF,$FF,$FF,$FF,$FF,$FF,$EE,$CC   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
    .db $FF,$FF,$FF,$FF,$FF,$FF,$EE,$CC   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
; tiles $94-$95: its skirt, animation frame 1
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   11.111.111.111.1
;   1..11..11..11..1
    .db $FF,$FF,$FF,$FF,$FF,$FF,$DD,$99   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
    .db $FF,$FF,$FF,$FF,$FF,$FF,$DD,$99   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
; tiles $96-$97: its skirt, animation frame 2
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1.111.111.111.11
;   ..11..11..11..11
    .db $FF,$FF,$FF,$FF,$FF,$FF,$BB,$33   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
    .db $FF,$FF,$FF,$FF,$FF,$FF,$BB,$33   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
; tiles $98-$99: its skirt, animation frame 3
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   1111111111111111
;   .111.111.111.111
;   .11..11..11..11.
    .db $FF,$FF,$FF,$FF,$FF,$FF,$77,$66   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
    .db $FF,$FF,$FF,$FF,$FF,$FF,$77,$66   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
