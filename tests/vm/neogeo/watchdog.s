; The watchdog: a program that stops writing REG_DIPSW starts over. Only the MVS keeps something through that,
; its backup RAM: how many turns of a loop of 42 clocks it took is left there, and then in RESULTS.

                .include "test.inc"

MARK            equ     $D08000
TURNS           equ     $D08004

test            tst.b   BIOS_MVS_FLAG
                beq.w   pass
                move.b  d0,REG_SRAMUNLOCK
                cmp.l   #'WDOG',MARK
                beq.s   .after
                move.l  #'WDOG',MARK
                clr.l   TURNS
                lea     TURNS,a0
                moveq   #0,d0
                move.b  d0,REG_DIPSW
.wait           addq.l  #1,d0           ; 8
                move.l  d0,(a0)         ; 12
                nop                     ; 4
                nop                     ; 4
                nop                     ; 4
                bra.s   .wait           ; 10
.after          move.l  TURNS,RESULTS
                clr.l   MARK
                bra.w   pass
