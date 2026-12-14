; A call and a return, for the debugger tests: `double` doubles A. The SID's voice 1 plays a
; sawtooth, so there is sound to hear. A PRG with a BASIC line SYS to `start`.

.org $0801
.basic_sys

start:  LDA #15                 ; full volume
        STA SIGVOL
        LDA #$00                ; attack and decay at once, sustain at full
        STA ATDCY1
        LDA #$F0
        STA SUREL1
        LDA #$20
        STA FREHI1
        LDA #$21                ; sawtooth, gate on
        STA VCREG1
        LDA #21                 ; @start
        JSR double              ; @call
        TAX                     ; @after

loop:   JMP loop                ; @loop

double: ASL A                   ; @double
        RTS                     ; @return

; nothing after this line assembles                                    @nocode
