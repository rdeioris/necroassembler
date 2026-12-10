; A call and a return, for the debugger tests: `double` doubles d0 into d1.

                dc.l    $00FFFE00, start
                dcb.l   62, start
                .cartridge
                .cartridge_title "NECROASSEMBLER DEBUGGER TEST"

start:          move.b  IO_VERSION,d0           ; TMSS: consoles that have it want 'SEGA'
                andi.b  #$0F,d0
                beq.s   .no_tmss
                move.l  #'SEGA',TMSS
.no_tmss:       moveq   #21,d0                  ; @start
                bsr.s   double                  ; @call
                move.l  d1,d2                   ; @after

loop:           bra.s   loop                    ; @loop

double:         move.l  d0,d1                   ; @double
                add.l   d1,d1
                rts                             ; @return

; nothing after this line assembles                                    @nocode
