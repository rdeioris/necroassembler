; What the Neo Geo test programs share: the vectors, the header, and the result. A program includes this,
; then has `test` (run with interrupts off and the stack at $10F300), `vblank` and `timer` handlers, and
; ends with `bra pass`. `expect_b`, `expect_w` and `expect_l` count the checks: the first that fails leaves
; its number in RESULT, where $600D means that all passed.

RESULT          equ     $100000
RESULTS         equ     $100010                 ; a program's figures for the Rust test
CHECKS          equ     $10FE00

                dc.l    $10F300,$C00402
                dcb.l   23,fault                ; vectors 2-24
                dc.l    vblank,timer,reset_int
                dcb.l   36,fault
                .cartridge user,start_pressed,demo_end,coin_sound

expect_b        macro
                addq.w  #1,CHECKS
                move.l  d7,-(sp)
                move.b  \1,d7
                cmp.b   \2,d7
                movem.l (sp)+,d7        ; leaves the flags
                bne.w   fail
                endm
expect_w        macro
                addq.w  #1,CHECKS
                move.l  d7,-(sp)
                move.w  \1,d7
                cmp.w   \2,d7
                movem.l (sp)+,d7        ; leaves the flags
                bne.w   fail
                endm
expect_l        macro
                addq.w  #1,CHECKS
                move.l  d7,-(sp)
                move.l  \1,d7
                cmp.l   \2,d7
                movem.l (sp)+,d7        ; leaves the flags
                bne.w   fail
                endm

user            clr.w   CHECKS
                bra.w   test

pass            move.w  #$2700,sr               ; nothing moves any more
                move.w  #$600D,RESULT
.done           move.b  d0,REG_DIPSW
                bra.s   .done
fail:           move.w  #$2700,sr
                move.w  CHECKS,RESULT
.done           move.b  d0,REG_DIPSW
                bra.s   .done
fault           move.w  #$FA17,RESULT
.done           bra.s   .done

reset_int       move.w  #1,REG_IRQACK
                rte

; Programs that say nothing of these get plain ones
                ifnd    OWN_ENTRIES
start_pressed
demo_end
coin_sound      rts
                endc
                ifnd    OWN_VBLANK
vblank          move.w  #4,REG_IRQACK
                rte
                endc
                ifnd    OWN_TIMER
timer           move.w  #2,REG_IRQACK
                rte
                endc

; Waits for the raster line in d0 ($0F8-$1FF); changes d1.
wait_raster     move.w  REG_LSPCMODE,d1
                lsr.w   #7,d1
                cmp.w   d0,d1
                bne.s   wait_raster
                move.b  d0,REG_DIPSW
                rts
