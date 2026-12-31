; The memory card: the bus's two halves and the locks, then CARD's commands on a card that starts blank. The
; Rust test and compare.py put one in.

                .include "test.inc"

GAME            equ     $1234
BUFFER          equ     $101000
DATA            equ     $102000

; CARD's command \1, and the answer \2
card            macro
                move.b  #\1,BIOS_CARD_COMMAND
                move.b  #$55,BIOS_CARD_ANSWER
                jsr     BIOS_CARD
                move.b  d0,REG_DIPSW
                expect_b #\2,BIOS_CARD_ANSWER
                endm

test            move.b  REG_STATUS_B,d0
                and.b   #$70,d0
                expect_b #0,d0                  ; in, and not protected
                lea     MEMCARD,a0
                expect_w #$FF00,(a0)            ; blank
                expect_b #$FF,(a0)
                move.b  d0,REG_CRDUNLOCK1
                move.b  d0,REG_CRDUNLOCK2
                move.w  #$1234,(a0)
                expect_w #$FF34,(a0)
                expect_w #$FF34,$1000(a0)       ; 2 KB, over and over
                move.w  #$0056,2(a0)
                expect_l #$FF34FF56,(a0)
                move.b  d0,REG_CRDLOCK1         ; either lock is enough
                move.w  #1,(a0)
                expect_w #$FF34,(a0)
                move.b  d0,REG_CRDUNLOCK1
                move.b  d0,REG_CRDLOCK2
                move.w  #2,(a0)
                expect_w #$FF34,(a0)

                lea     DATA,a0
                moveq   #0,d0
.fill           move.b  d0,(a0)+
                addq.b  #7,d0
                cmp.l   #DATA+2048,a0
                bne.s   .fill

                card    1,$81                   ; not formatted
                jsr     BIOS_CARD_ERROR         ; now it is, and the search ran
                expect_b #0,BIOS_CARD_ANSWER
                move.w  #GAME,BIOS_CARD_FCB
                card    1,0
                expect_w #0,BIOS_CARD_SUB

                move.l  #DATA,BIOS_CARD_START
                move.w  #200,BIOS_CARD_SIZE     ; four blocks
                move.b  #3,BIOS_CARD_SUB
                card    3,0
                move.l  #DATA+100,BIOS_CARD_START
                move.w  #64,BIOS_CARD_SIZE      ; one
                move.b  #14,BIOS_CARD_SUB
                card    3,0
                move.w  #GAME+1,BIOS_CARD_FCB   ; another game's
                move.b  #3,BIOS_CARD_SUB
                card    3,0
                move.w  #GAME,BIOS_CARD_FCB
                card    1,0
                expect_w #$4008,BIOS_CARD_SUB

; read back: no more than is asked for, or than there is
                move.b  #3,BIOS_CARD_SUB
                move.w  #150,BIOS_CARD_SIZE
                bsr.w   load
                move.w  #150,d0
                bsr.w   same
                expect_b #$EE,BUFFER+150
                move.w  #1000,BIOS_CARD_SIZE
                bsr.w   load
                move.w  #200,d0
                bsr.w   same
                expect_b #0,BUFFER+255          ; the last block's end
                expect_b #$EE,BUFFER+256

; the first data again, now in five blocks of which two are the old ones' neighbours
                move.l  #DATA,BIOS_CARD_START
                move.w  #300,BIOS_CARD_SIZE
                move.b  #3,BIOS_CARD_SUB
                card    3,0
                bsr.w   load
                move.w  #300,d0
                bsr.w   same

; the titles, in the directory's order
                move.l  #BUFFER,BIOS_CARD_START
                clr.w   BIOS_CARD_SIZE
                card    5,0
                expect_w #GAME,BIOS_CARD_FCB
                expect_b #3,BIOS_CARD_SUB
                expect_w #1,BIOS_CARD_SIZE
                expect_l DATA+16,BUFFER+16
                card    5,0
                expect_b #14,BIOS_CARD_SUB
                expect_l DATA+100,BUFFER
                card    5,0
                expect_w #GAME+1,BIOS_CARD_FCB
                card    5,$82
                expect_w #3,BIOS_CARD_SIZE

; the user's name
                move.l  #BUFFER,BIOS_CARD_START
                card    7,0
                expect_l #'    ',BUFFER+12
                move.l  #DATA+4,BIOS_CARD_START
                card    6,0
                move.l  #BUFFER,BIOS_CARD_START
                card    7,0
                expect_l DATA+16,BUFFER+12

; too much for it, and what isn't there
                move.w  #2048-7*64+1,BIOS_CARD_SIZE
                move.w  #GAME,BIOS_CARD_FCB
                move.b  #5,BIOS_CARD_SUB
                card    3,$84
                card    4,$82
                card    2,$82
                move.b  #14,BIOS_CARD_SUB
                card    4,0
                card    2,$82

; a wrong first FAT is mended from its copy; two are an error
                move.b  d0,REG_CRDUNLOCK1
                move.b  d0,REG_CRDUNLOCK2
                move.w  #$77,MEMCARD+2*(3*64+9)
                card    1,0
                expect_w #8,BIOS_CARD_SUB
                move.b  d0,REG_CRDUNLOCK1
                move.b  d0,REG_CRDUNLOCK2
                move.w  #$77,MEMCARD+2*(3*64+9)
                move.w  #$77,MEMCARD+2*(4*64+10)
                card    1,$83
                card    0,0
                card    1,0
                expect_w #0,BIOS_CARD_SUB
                bra.w   pass

; Loads to the buffer, filled with $EE before
load            lea     BUFFER,a0
                move.l  a0,BIOS_CARD_START
                move.w  #1024/4-1,d0
.fill           move.l  #$EEEEEEEE,(a0)+
                dbra    d0,.fill
                card    2,0
                rts

; The buffer's first d0 bytes are the data's
same            lea     BUFFER,a0
                lea     DATA,a1
                subq.w  #1,d0
.next           cmpm.b  (a0)+,(a1)+
                bne.w   fail
                dbra    d0,.next
                rts
