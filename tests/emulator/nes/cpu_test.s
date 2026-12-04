; NES (NROM, 16 KiB PRG) CPU test. The harness runs it in MAME and checks RAM.
;
; PLATFORM nes
; DRIVER nes
; FRAMES 30
; EXPECT $0300 29 B1 15 9F 37 0C 05 42
;   $0300-01  CRC-16/CCITT-FALSE of "123456789" (= $29B1)
;   $0302-03  123 * 45 (= $159F) by shift-and-add
;   $0304     sum of 1..10 through abs,X (= 55)
;   $0305     sum of a .repeat-generated table (0+4+8 = 12)
;   $0306     forward-referenced zero page variable (zero page form chosen after pass 1)
;   $0307     done marker

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 0
.org $C000 $FFFF

crc_lo  = $00
crc_hi  = $01
ptr     = $02
mul_a   = $05
mul_b   = $06
res_lo  = $07
res_hi  = $08
RESULT  = $0300

.macro store_at value, offset
    LDA #value
    STA RESULT+offset
.endmacro

reset:
    SEI
    CLD
    LDX #$FF
    TXS

    ; --- CRC-16/CCITT-FALSE over "123456789"
    LDA #$FF
    STA crc_lo
    STA crc_hi
    LDA #<data
    STA ptr
    LDA #>data
    STA ptr+1
    LDY #0
.next:
    LDA (ptr),Y
    JSR crc_byte
    INY
    CPY #data_end - data
    BNE .next
    LDA crc_hi
    STA RESULT
    LDA crc_lo
    STA RESULT+1

    ; --- 123 * 45
    LDA #123
    STA mul_a
    LDA #45
    STA mul_b
    JSR multiply
    LDA res_hi
    STA RESULT+2
    LDA res_lo
    STA RESULT+3

    ; --- sum of 1..10 with abs,X
    LDA #0
    LDX #9
.sum:
    CLC
    ADC table,X
    DEX
    BPL .sum
    STA RESULT+4

    ; --- sum of the .repeat table
    LDA #0
    LDX #rtable_end - rtable - 1
.rsum:
    CLC
    ADC rtable,X
    DEX
    BPL .rsum
    STA RESULT+5

    ; --- forward reference to a zero page constant
    LDA #5
    STA fwd_zp
    LDA fwd_zp
    STA RESULT+6

    store_at $42, 7
.forever:
    JMP .forever

crc_byte:
    EOR crc_hi
    STA crc_hi
    LDX #8
.bit:
    ASL crc_lo
    ROL crc_hi
    BCC .nox
    LDA crc_hi
    EOR #$10
    STA crc_hi
    LDA crc_lo
    EOR #$21
    STA crc_lo
.nox:
    DEX
    BNE .bit
    RTS

multiply:
    LDA #0
    STA res_lo
    STA res_hi
    LDX #8
.loop:
    ASL res_lo
    ROL res_hi
    ASL mul_b
    BCC .skip
    CLC
    LDA res_lo
    ADC mul_a
    STA res_lo
    LDA res_hi
    ADC #0
    STA res_hi
.skip:
    DEX
    BNE .loop
    RTS

data:
    .db "123456789"
data_end:

table:
    .db 1, 2, 3, 4, 5, 6, 7, 8, 9, 10

rtable:
.repeat 3, i
    .db i * 4
.endrepeat
rtable_end:

fwd_zp = $10

nmi:
irq:
    RTI

.goto $FFFA
    .dw nmi, reset, irq
