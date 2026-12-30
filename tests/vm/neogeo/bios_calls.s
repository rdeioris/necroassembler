; Our system ROM as a program sees it: the requests it makes, SYSTEM_INT1, and each call's effect on the
; variables and VRAM. The Rust test puts a coin in and presses Start on the MVS.

OWN_ENTRIES     equ     1
OWN_VBLANK      equ     1
                include "test.inc"

requests        equ     $100100                 ; each USER_REQUEST, in order
count           equ     $100108
started         equ     $10010A                 ; BIOS_START_FLAG as PLAYER_START got it
coins           equ     $10010C

test            move.w  count,d0
                addq.w  #1,count
                lea     requests,a0
                move.b  BIOS_USER_REQUEST,(a0,d0.w)
                bne.s   .running
                expect_l #0,$100200             ; work RAM starts clear
                expect_b #$80,BIOS_SYSTEM_MODE
                move.b  REG_STATUS_B,d0
                and.b   #$80,d0
                expect_b d0,BIOS_MVS_FLAG
                bsr.w   calls
                jmp     BIOS_SYSTEM_RETURN

.running        move.b  #1,BIOS_USER_MODE
                move.w  #7,REG_IRQACK
                move.w  #$2000,sr
                cmp.b   #2,BIOS_USER_REQUEST
                bne.s   .title
                tst.b   BIOS_MVS_FLAG
                beq.w   .home
.wait           move.b  d0,REG_DIPSW            ; the MVS's demo, until the coin
                bra.s   .wait
.home           tst.b   started
                beq.s   .home
                bra.w   pass
.title          tst.b   started                 ; and its title, until Start
                beq.s   .title
                move.w  #$2700,sr
                expect_w #1,coins
                expect_b #0,$D00034             ; the credit is taken
                bra.w   pass

start_pressed   move.b  BIOS_START_FLAG,started
                move.b  #1,BIOS_PLAYER_MOD1
                rts
demo_end        rts
coin_sound      addq.w  #1,coins
                rts

BIOS_PLAYER_MOD1 equ    $10FDB6

vblank          btst    #7,BIOS_SYSTEM_MODE
                bne.s   .game
                jmp     BIOS_SYSTEM_INT1
.game           movem.l d0-d7/a0-a6,-(sp)
                move.w  #4,REG_IRQACK
                move.b  d0,REG_DIPSW
                jsr     BIOS_SYSTEM_IO
                movem.l (sp)+,d0-d7/a0-a6
                rte

calls           jsr     BIOS_FIX_CLEAR
                move.w  #FIXMAP,d0
                bsr.w   vram
                expect_w #$20,d0
                move.w  #FIXMAP+32,d0
                bsr.w   vram
                expect_w #$FF,d0
                move.w  #FIXMAP+38*32+31,d0
                bsr.w   vram
                expect_w #$FF,d0
                move.w  #FIXMAP+39*32+31,d0
                bsr.w   vram
                expect_w #$20,d0

                jsr     BIOS_LSP_1ST
                move.w  #SCB2+5,d0
                bsr.w   vram
                expect_w #$0FFF,d0
                move.w  #SCB3+381,d0
                bsr.w   vram
                expect_w #0,d0
                move.w  #SCB4+381,d0
                bsr.w   vram
                expect_w #$BE00,d0
                move.w  #SCB1+62,d0
                bsr.w   vram
                expect_w #$FF,d0

                move.l  #$20202020,BIOS_CREDIT_DEC      ; no credits yet
                jsr     BIOS_CREDIT_CHECK
                moveq   #$20,d0
                tst.b   BIOS_MVS_FLAG
                beq.s   .aes
                moveq   #0,d0
.aes            expect_b d0,BIOS_CREDIT_DEC
                expect_b d0,BIOS_CREDIT_DEC+1

                jsr     BIOS_CARD
                expect_b #$80,BIOS_CARD_ANSWER
                jsr     BIOS_CARD_ERROR
                jsr     BIOS_HOW_TO_PLAY
                jsr     BIOS_CONTROLLER_SETUP

; MESS_OUT, as its page's example: a pointer to a list, and a list in the buffer
                bset    #0,BIOS_MESS_BUSY
                move.l  BIOS_MESS_POINT,a0
                expect_l #$10FF00,a0
                move.l  #words,(a0)+
                clr.l   (a0)+
                move.w  #$0003,(a0)+            ; a word at row 10
                move.w  #FIXMAP+10,(a0)+
                move.l  #$02010000,(a0)+        ; words up to a 0
                move.w  #$0007,(a0)+
                move.l  #$12340000,(a0)+
                move.w  #0,(a0)+
                move.l  a0,BIOS_MESS_POINT
                jsr     BIOS_MESS_OUT           ; busy: nothing
                expect_l a0,BIOS_MESS_POINT
                bclr    #0,BIOS_MESS_BUSY
                jsr     BIOS_MESS_OUT
                expect_l #$10FF00,BIOS_MESS_POINT
                lea     written,a4
.look           move.w  (a4)+,d0
                beq.s   .seen
                bsr.w   vram
                expect_w (a4)+,d0
                bra.s   .look
.seen           rts

; The word at VRAM address d0, in d0
vram            move.w  d0,REG_VRAMADDR
                nop
                nop
                nop
                nop
                move.w  REG_VRAMRW,d0
                rts

words           dc.w    $0001,$15FF             ; bytes, upper half $15, up to $FF
                dc.w    $2002                   ; to the right
                dc.w    $0003,FIXMAP+5*32+8
                dc.w    $0004
                dc.l    .text
                dc.w    $0005,1                 ; the next row
                dc.w    $0006                   ; the text goes on
                dc.w    $0101,$1602             ; two bytes
                dc.w    $0005,1
                dc.w    $0007
                dc.b    "CD"
                dc.w    $0003,FIXMAP+5*32+12    ; a letter two tiles high
                dc.w    $3108
                dc.b    "A",$FF
                dc.w    $0003,FIXMAP+5*32+15
                dc.w    $000A
                dc.l    .sub
                dc.w    0
.text           dc.b    "AB",$FF,"X",$FF,0
.sub            dc.w    $030C,$0147             ; three times
                dc.w    $030D,$42FF             ; three, counting up
                dc.w    $000B

written         dc.w    FIXMAP+5*32+8,$1541,FIXMAP+6*32+8,$1542
                dc.w    FIXMAP+5*32+9,$1558
                dc.w    FIXMAP+5*32+10,$1643,FIXMAP+6*32+10,$1644
                dc.w    FIXMAP+5*32+12,$3121,FIXMAP+5*32+13,$3161
                dc.w    FIXMAP+5*32+15,$0147,FIXMAP+7*32+15,$0147
                dc.w    FIXMAP+8*32+15,$42FF,FIXMAP+9*32+15,$4200
                dc.w    FIXMAP+10*32+15,$4201,FIXMAP+10,$1234,0
