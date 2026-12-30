; A call and a return, for the debugger tests: `double` doubles A. The TIA's channel 0 plays
; a pure tone, so there is sound to hear. A 4 KiB cartridge.

.org $F000

reset:  SEI
        CLD
        LDX #$FF
        TXS
        LDA #12                 ; channel 0: a pure tone at full volume
        STA AUDC0
        LDA #15
        STA AUDF0
        STA AUDV0
        LDA #21                 ; @start
        JSR double              ; @call
        TAX                     ; @after

loop:   JMP loop                ; @loop

double: ASL A                   ; @double
        RTS                     ; @return

.goto $FFFA
.dw reset, reset, reset

; nothing after this line assembles                                    @nocode
