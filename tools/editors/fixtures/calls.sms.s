; A call, a restart and banked code, for the debugger tests: `double` doubles A into B, RST $08
; doubles A, and banks 2 and 3 each hold a routine at $8000 (slot 2), which only the rom:
; breakpoint of a source line tells apart.

.org $0 $FFFF
.cartridge

        DI
        LD SP,$DFF0
        JP start

.goto $08                       ; RST $08
        ADD A,A
        RET

.goto $66
        RETN

.goto $100
start:  LD A,21                 ; @start
        CALL double             ; @call
        LD C,B                  ; @after
        RST $08                 ; @rst
        LD D,A                  ; @afterrst
        LD A,2
        LD (MAPPER_SLOT2),A     ; bank 2 in slot 2
        CALL $8000
        LD A,3
        LD (MAPPER_SLOT2),A     ; bank 3 in slot 2
        CALL $8000              ; @callbank
loop:   JR loop                 ; @loop

double: LD B,A                  ; @double
        SLA B
        RET                     ; @return

; bank 2, at $8000 in slot 2
.goto $8000
        LD E,2                  ; @bank2
        RET

; bank 3, assembled for $8000 too
.goto $C000
.logical $8000
        LD E,3                  ; @bank3
        RET
.endlogical

; nothing after this line assembles                                    @nocode
