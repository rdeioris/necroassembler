; A call and a return, for the debugger tests: `double` doubles A. The APU's first pulse
; channel plays a tone, so there is sound to hear.

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 0
.org $C000

reset:  SEI
        CLD
        LDX #$FF
        TXS
        LDA #$01                ; pulse 1 on: a 50% duty tone at full volume
        STA $4015
        LDA #$BF
        STA $4000
        LDA #$FD
        STA $4002
        LDA #$00
        STA $4003
        LDA #21                 ; @start
        JSR double              ; @call
        TAX                     ; @after

loop:   JMP loop                ; @loop

double: ASL A                   ; @double
        RTS                     ; @return

nmi:
irq:    RTI

.goto $FFFA
.dw nmi, reset, irq

; nothing after this line assembles                                    @nocode
