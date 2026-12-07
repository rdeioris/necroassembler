; Interrupts: the vertical blank NMI and the APU frame counter IRQ, both doing visible work.
; The NMI (PPUCTRL bit 7) runs at the start of every vertical blank: it counts frames, prints
; both counters and turns the colours on. The APU frame counter's IRQ ($4017 = 0: 4-step mode,
; IRQ on) fires every 29830 CPU cycles, a little slower than the 29780.5-cycle frame: its
; handler turns the picture grey from wherever the PPU is drawing, so the grey edge crawls
; down the screen, half a line a frame. The main loop does nothing at all.
;
;   necro -t nes -o interrupts.nes examples/nes/interrupts.s

.cartridge
.cartridge_prg_roms 1           ; 16 KiB of program at $C000
.cartridge_chr_roms 1           ; 8 KiB of tiles

.org $C000

ptr      = $00                  ; pointer for draw_text
nmi_count = $02                 ; 16-bit counters, low byte first
irq_count = $04
oam      = $0200                ; (cleared by the start-up code, no sprites here)

MASK_COLOUR = %00001010         ; PPUMASK: background on, left column on
MASK_GREY   = %00001011         ; the same plus bit 0: greyscale

; Interrupt sources on the NES:
;   NMI   the PPU at the start of the vertical blank, when PPUCTRL bit 7 is set. Cannot be
;         masked by SEI: only PPUCTRL turns it off.
;   IRQ   (masked by SEI) the APU frame counter (60 Hz, 4-step mode only), the DMC at the end
;         of a sample, and cartridge mappers: the MMC3's scanline counter is how games split the
;         screen at a chosen line. This NROM cartridge has no mapper, so the frame counter is the
;         IRQ we can show; it is not locked to the picture, which is why the edge moves.
; Greyscale keeps only the brightness bits of each colour: even the black backdrop ($0F)
; becomes grey ($00).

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

    ; colour stripes: rows 12-27 in pairs, alternating colour 2 and 3 (tiles $81, $82)
    LDA #$21
    STA PPUADDR
    LDA #$80                    ; $2000 + 12 * 32
    STA PPUADDR
    LDY #0                      ; row pair
.stripe:
    TYA
    AND #1
    CLC
    ADC #$81
    LDX #64                     ; two rows of 32 tiles
.tile:
    STA PPUDATA
    DEX
    BNE .tile
    INY
    CPY #8
    BNE .stripe
    ; attribute rows 3-6 (tile rows 12-27): palettes 0, 1, 2, 3
    LDA #$23
    STA PPUADDR
    LDA #$D8                    ; $23C0 + 3 * 8
    STA PPUADDR
    LDY #0
.attr_row:
    LDA attr_bytes,Y
    LDX #8
.attr:
    STA PPUDATA
    DEX
    BNE .attr
    INY
    CPY #4
    BNE .attr_row

    BIT PPUSTATUS
    LDA #0
    STA PPUSCROLL
    STA PPUSCROLL
    LDA #MASK_COLOUR
    STA PPUMASK

    ; ---- interrupts on
.vblank:
    BIT PPUSTATUS               ; start the NMIs at a vertical blank
    BPL .vblank
    LDA #%10000000              ; PPUCTRL bit 7: NMI at every vertical blank
    STA PPUCTRL
    LDA #%00000000              ; $4017: 4-step sequence (bit 7 = 0), frame IRQ on (bit 6 = 0)
    STA JOY2
    CLI                         ; let IRQs through

forever:
    JMP forever                 ; everything else happens in the interrupt handlers

; ---- the NMI: start of the vertical blank (scanline 241)
nmi:
    PHA                         ; an interrupt can come between any two instructions: save
    TXA                         ; every register it uses
    PHA

    INC nmi_count
    BNE .no_carry
    INC nmi_count+1
.no_carry:
    LDA #>($2000 + 6 * 32 + 23) ; the NMI count, after the "$" on row 6
    STA PPUADDR
    LDA #<($2000 + 6 * 32 + 23)
    STA PPUADDR
    LDX #nmi_count
    JSR print_hex16
    LDA #>($2000 + 8 * 32 + 23) ; the IRQ count, on row 8
    STA PPUADDR
    LDA #<($2000 + 8 * 32 + 23)
    STA PPUADDR
    LDX #irq_count
    JSR print_hex16

    LDA #0                      ; the scroll, after the PPUADDR writes
    STA PPUSCROLL
    STA PPUSCROLL
    LDA #MASK_COLOUR            ; the new frame starts in colour
    STA PPUMASK

    PLA
    TAX
    PLA
    RTI

; ---- the IRQ: here only the APU frame counter (BRK also comes here, and is not used)
irq:
    PHA
    LDA SND_CHN                 ; reading $4015 acknowledges the frame IRQ; without it the IRQ
                                ; line stays low and the handler would run again at once
    LDA #MASK_GREY              ; greyscale from this point of the picture down
    STA PPUMASK
    INC irq_count
    BNE .no_carry
    INC irq_count+1
.no_carry:
    PLA
    RTI

; Writes the 16-bit number at zero page X (low byte first) as 4 hex digits to PPUDATA.
print_hex16:
    LDA 1,X                     ; high byte first
    JSR print_hex8
    LDA 0,X
print_hex8:
    PHA
    LSR
    LSR
    LSR
    LSR
    JSR print_digit
    PLA
    AND #$0F
print_digit:
    CMP #10
    BCC .decimal
    ADC #'A' - 10 - 1 - '0'     ; carry is set here: A-F
.decimal:
    ADC #'0'
    STA PPUDATA
    RTS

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
    text  3,  4, "INTERRUPTS: NMI AND IRQ"
    text  6,  4, "NMI (VBLANK)      $"
    text  8,  4, "IRQ (APU FRAME)   $"
    text 29,  3, "THE IRQ TURNS THE REST GREY"
    .db 0

; attribute bytes for rows 12-15, 16-19, 20-23, 24-27: all four quarters the same palette
attr_bytes:
    .db %00000000, %01010101, %10101010, %11111111

palettes:
    .db $0F, $30, $16, $27      ; background 0: white text; red, orange stripes
    .db $0F, $30, $28, $2A      ; background 1: yellow, green
    .db $0F, $30, $2C, $12      ; background 2: cyan, blue
    .db $0F, $30, $14, $24      ; background 3: purple, pink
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
.goto $0280                   ; tile $28 = '('
    glyph $08,$10,$20,$20,$20,$10,$08,$00   ; (
    glyph $20,$10,$08,$08,$08,$10,$20,$00   ; )
.goto $0300                   ; tile $30 = '0'
    glyph $38,$44,$4C,$54,$64,$44,$38,$00   ; 0
    glyph $10,$30,$10,$10,$10,$10,$38,$00   ; 1
    glyph $38,$44,$04,$18,$20,$40,$7C,$00   ; 2
    glyph $7C,$08,$10,$08,$04,$44,$38,$00   ; 3
    glyph $08,$18,$28,$48,$7C,$08,$08,$00   ; 4
    glyph $7C,$40,$78,$04,$04,$44,$38,$00   ; 5
    glyph $18,$20,$40,$78,$44,$44,$38,$00   ; 6
    glyph $7C,$04,$08,$10,$20,$20,$20,$00   ; 7
    glyph $38,$44,$44,$38,$44,$44,$38,$00   ; 8
    glyph $38,$44,$44,$3C,$04,$08,$30,$00   ; 9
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
.goto $04B0                   ; tile $4B = 'K'
    glyph $44,$48,$50,$60,$50,$48,$44,$00   ; K
    glyph $40,$40,$40,$40,$40,$40,$7C,$00   ; L
    glyph $44,$6C,$54,$54,$44,$44,$44,$00   ; M
    glyph $44,$44,$64,$54,$4C,$44,$44,$00   ; N
.goto $0500                   ; tile $50 = 'P'
    glyph $78,$44,$44,$78,$40,$40,$40,$00   ; P
    glyph $38,$44,$44,$44,$54,$48,$34,$00   ; Q
    glyph $78,$44,$44,$78,$50,$48,$44,$00   ; R
    glyph $3C,$40,$40,$38,$04,$04,$78,$00   ; S
    glyph $7C,$10,$10,$10,$10,$10,$10,$00   ; T
    glyph $44,$44,$44,$44,$44,$44,$38,$00   ; U
    glyph $44,$44,$44,$44,$44,$28,$10,$00   ; V
.goto $0590                   ; tile $59 = 'Y'
    glyph $44,$44,$28,$10,$10,$10,$10,$00   ; Y

.goto $0810                   ; tile $81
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
