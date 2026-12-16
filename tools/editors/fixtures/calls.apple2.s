; A call and a return, for the debugger tests: `double` doubles A. The loop clicks the
; speaker, so there is sound to hear. A DOS 3.3 binary loaded at $0803.

.org $0803

start:  LDA #21                 ; @start
        JSR double              ; @call
        TAX                     ; @after

loop:   BIT SPKR                ; @loop
        JMP loop

double: ASL A                   ; @double
        RTS                     ; @return

; nothing after this line assembles                                    @nocode
