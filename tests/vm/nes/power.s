; The NES at power-on (tools/vm/compare.py --target nes): the CPU's registers as RESET leaves
; them, the first $2002 and $4015 reads, and how long the vertical blank flag takes to come.
;
;   $07F0-$07F4  A, X, Y, S and P (as PHP pushes it: B and bit 5 set) at the reset vector
;   $07F5        the first $2002 read (cycle 13 after the vector)
;   $07F6        the first $4015 read
;   $07F7/$07F8  rounds of the poll loop (12 cycles; 13 when X wraps) until $2002 bit 7 reads set:
;                the first vertical blank (the wiki's "PPU power up state": about cycle 27,384)
;   $07F9/$07FA  the same from there to the second
;   $07FB        $4015 then: bit 6 is the frame interrupt, $4017 being $00 at power-on (4-step,
;                IRQ on); it is set 29,830 cycles after power-on and nothing has read it since
;
;   necro -t nes -o power.nes tests/vm/nes/power.s

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

.org $C000
    .include "common.inc"

power_reset:
    STA $07F0
    STX $07F1
    STY $07F2
    PHP
    PLA
    STA $07F4
    TSX
    STX $07F3
    LDA PPUSTATUS
    STA $07F5
    LDA SND_CHN
    STA $07F6
    LDX #0
    LDY #0
.first:
    INX
    BNE .first_read
    INY
.first_read:
    BIT PPUSTATUS
    BPL .first
    STX $07F7
    STY $07F8
    LDX #0
    LDY #0
.second:
    INX
    BNE .second_read
    INY
.second_read:
    BIT PPUSTATUS
    BPL .second
    STX $07F9
    STY $07FA
    LDA SND_CHN
    STA $07FB
    LDA #0
    STA $07FC
    STA $07FD
    STA $07FE
    JMP init

main:
    JSR sync
    JMP finish

nmi:
irq:
    RTI

.goto $FFFA
    .dw nmi, power_reset, irq

.org $0000 $1FFF
