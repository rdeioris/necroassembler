; A call and a return, for the debugger tests: `double` doubles d0 into d1. A sprite is on the picture,
; and the V ROM has a sample.

                dc.l    $10F300, $C00402
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge start

start:          move.w  #$7FFF,PALETTES+$3E     ; palette 1, colour 15
                move.w  #1,REG_VRAMMOD
                move.w  #SCB1+64,REG_VRAMADDR   ; sprite 1: tile 1, palette 1
                move.w  #1,REG_VRAMRW
                move.w  #$0100,REG_VRAMRW
                move.w  #SCB2+1,REG_VRAMADDR
                move.w  #$0FFF,REG_VRAMRW
                move.w  #SCB3+1,REG_VRAMADDR
                move.w  #(496-32)<<7|1,REG_VRAMRW
                move.w  #SCB4+1,REG_VRAMADDR
                move.w  #24<<7,REG_VRAMRW

                moveq   #21,d0                  ; @start
                bsr.s   double                  ; @call
                move.l  d1,d2                   ; @after

                move.w  #$2000,sr
loop:           move.b  d0,REG_DIPSW
                addq.w  #1,d3
                cmp.w   #3,d7
                bne.s   loop
                move.w  d7,d4                   ; @frames
.done:          move.b  d0,REG_DIPSW            ; @loop
                bra.s   .done

double:         move.l  d0,d1                   ; @double
                add.l   d1,d1
                rts                             ; @return

vblank:         move.w  #4,REG_IRQACK
                addq.w  #1,d7
                rte
fault:          bra.s   fault

                .crom
                dcb.b   128,0
                dcb.b   128,$55

                .vrom
hit:            dcb.b   256,$17

                .mrom
                .z80    "calls.neogeo.z80.s"

; nothing after this line assembles                                    @nocode
