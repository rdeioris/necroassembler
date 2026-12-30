; MVS: coins, credits and starts, as the arcade's system ROM wants them; it runs on the AES too.
; The system ROM owns the machine between games. It starts the cartridge again and again with a request: set
; yourself up, show the demo, show the title because there is a credit. Its SYSTEM_IO, called every frame,
; reads the pads and coins, takes the credits, and calls the cartridge back for a coin and for a start.
;
;   necro -t neogeo -o mvs.neo examples/neogeo/mvs.s

FIX             equ     FIXMAP
PLAYER_MOD      equ     $10FDB6                 ; player 1's: 0 not in the game, 1 playing
CREDITS         equ     BACKUPRAM+$34           ; player 1's, two decimal digits

INIT            equ     0                       ; BIOS_USER_MODE's values
SHOWING         equ     1                       ; the demo or the title
IN_GAME         equ     2

frame_done      equ     RAMSTART                ; set by the vertical blank
frames          equ     RAMSTART+2              ; left of this second
seconds         equ     RAMSTART+4              ; left of the demo, the game or the end
playing         equ     RAMSTART+6
score           equ     RAMSTART+8              ; four decimal digits
coin_flash      equ     RAMSTART+10
digits          equ     RAMSTART+12

                dc.l    $10F300, $C00402
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge user, player_start, demo_end, coin_sound
                .cartridge_name "MVS"
                .cartridge_ngh $1990

; The system ROM's requests come here, with the stack empty and interrupts off.
user:           move.b  BIOS_USER_REQUEST,d0
                cmp.b   #2,d0
                bcc.s   show
                clr.w   score                   ; 0, set yourself up (1 is the boot animation, not ours)
                clr.w   coin_flash
                jmp     BIOS_SYSTEM_RETURN

show:           lea     palettes(pc),a0
                lea     PALETTES,a1
                moveq   #3*16-1,d0
.colour:        move.w  (a0)+,(a1)+
                dbra    d0,.colour
                move.w  #$0300,BACKDROP
                jsr     BIOS_FIX_CLEAR
                clr.w   playing
                move.w  #20,seconds
                move.w  #60,frames
                move.b  #SHOWING,BIOS_USER_MODE
                lea     title(pc),a0
                move.w  #FIX+12*32+8,d1
                moveq   #0,d2
                bsr.w   print
                move.w  #$2000,sr

every_frame:    clr.w   frame_done
.wait:          tst.w   frame_done
                beq.s   .wait
                bsr.w   status
                tst.w   playing
                bne.s   game
                bsr.w   clock                   ; the demo ends after 20 seconds; with a credit the title
                bne.s   every_frame             ; waits for the start, which the system counts down
                cmp.b   #3,BIOS_USER_REQUEST
                beq.s   every_frame
                jmp     BIOS_SYSTEM_RETURN

; The game: A is worth ten points for as long as the time lasts.
game:           btst    #CNT_A,BIOS_P1CHANGE
                beq.s   .time
                move.b  score+1,d0
                moveq   #$10,d1
                and.b   #$EF,ccr                ; no carry into the first digits
                abcd    d1,d0
                move.b  d0,score+1
                move.b  score,d0
                moveq   #0,d1
                abcd    d1,d0
                move.b  d0,score
.time:          bsr.w   clock
                bne.s   every_frame
                clr.b   PLAYER_MOD              ; the player is out: the system decides what is next
                move.b  #INIT,BIOS_USER_MODE
                jmp     BIOS_SYSTEM_RETURN

; A frame of the clock: Z when the seconds are over.
clock:          tst.w   seconds
                beq.s   .over
                subq.w  #1,frames
                bne.s   .on
                move.w  #60,frames
                subq.w  #1,seconds
.over:          rts
.on:            moveq   #1,d0
                rts

; The line under the title, the seconds, the score and the credits.
status:         lea     time(pc),a0
                move.w  #FIX+12*32+16,d1
                moveq   #1,d2
                bsr.w   print
                moveq   #0,d0
                move.w  seconds,d0
                divu    #10,d0
                move.l  d0,d3
                lsl.w   #4,d0
                swap    d3
                or.w    d3,d0
                move.w  #FIX+23*32+16,d1
                moveq   #2,d3
                bsr.w   number
                lea     points(pc),a0
                move.w  #FIX+12*32+18,d1
                moveq   #1,d2
                bsr.w   print
                move.w  score,d0
                move.w  #FIX+21*32+18,d1
                moveq   #4,d3
                bsr.w   number

                lea     go(pc),a0
                tst.w   playing
                bne.s   .line
                lea     press(pc),a0
                tst.b   BIOS_MVS_FLAG
                beq.s   .line
                tst.b   CREDITS
                bne.s   .line
                lea     insert(pc),a0
.line:          move.w  #FIX+13*32+12,d1
                moveq   #2,d2
                bsr.s   print
                tst.b   BIOS_MVS_FLAG
                beq.s   .home
                lea     credit(pc),a0
                moveq   #1,d2
                tst.w   coin_flash              ; lit for a while after a coin
                beq.s   .credit
                subq.w  #1,coin_flash
                moveq   #2,d2
.credit:        move.w  #FIX+26*32+26,d1
                bsr.s   print
                moveq   #0,d0
                move.b  CREDITS,d0
                move.w  #FIX+33*32+26,d1
                moveq   #2,d3
                bsr.s   number
.home:          rts

; Prints the d3 digits of d0, a digit in each four bits, at d1.
number:         lea     digits+4,a0
                clr.b   (a0)
                move.w  d3,d4
                subq.w  #1,d4
.digit:         move.w  d0,d2
                and.w   #15,d2
                add.b   #'0',d2
                move.b  d2,-(a0)
                lsr.w   #4,d0
                dbra    d4,.digit
                moveq   #0,d2
; Prints the text at a0, ended by a 0, from the fix map's word d1 on, in palette d2: the built-in S ROM has
; a tile for each character, with its code. The map goes down the columns, so the next one is 32 words on.
print:          move.w  #32,REG_VRAMMOD
                move.w  d1,REG_VRAMADDR
                ror.w   #4,d2                   ; the palette is in bits 15-12
.next:          clr.w   d0
                move.b  (a0)+,d0
                beq.s   .done
                or.w    d2,d0
                move.w  d0,REG_VRAMRW
                bra.s   .next
.done:          rts

; The system ROM has the vertical blank while its mode's bit 7 is 0.
vblank:         btst    #7,BIOS_SYSTEM_MODE
                bne.s   .ours
                jmp     BIOS_SYSTEM_INT1
.ours:          movem.l d0-d7/a0-a6,-(sp)
                move.w  #4,REG_IRQACK
                move.b  d0,REG_DIPSW
                jsr     BIOS_SYSTEM_IO          ; it may not come back: a coin starts the title
                move.w  #1,frame_done
                movem.l (sp)+,d0-d7/a0-a6
                rte

; A start button, with a credit for it: BIOS_START_FLAG has a bit for each player asking, and must keep only
; those that start. Their credits are then taken.
player_start:   btst    #0,BIOS_START_FLAG
                beq.s   .nobody
                tst.w   playing
                bne.s   .nobody
                move.w  #1,playing
                move.w  #10,seconds
                move.w  #60,frames
                clr.w   score
                move.b  #1,PLAYER_MOD
                move.b  #IN_GAME,BIOS_USER_MODE
                move.b  #1,BIOS_START_FLAG
                rts
.nobody:        clr.b   BIOS_START_FLAG
                rts

; The system leaves the demo for the title.
demo_end:       rts

coin_sound:     move.b  #$10,REG_SOUND
                move.w  #30,coin_flash
                rts

fault:          bra.s   fault                   ; the watchdog resets the machine

palettes:       dc.w    $8000, $7FFF
                dcb.w   14, $8000
                dc.w    $8000, $0977
                dcb.w   14, $8000
                dc.w    $8000, $0FD2
                dcb.w   14, $8000

title:          dc.b    "TEN SECOND GAME", 0
time:           dc.b    "TIME", 0
points:         dc.b    "SCORE", 0
insert:         dc.b    " INSERT COIN ", 0
press:          dc.b    " PRESS START ", 0
go:             dc.b    "PRESS A, FAST", 0
credit:         dc.b    "CREDIT", 0
                even

                .mrom
                .z80    "mvs_sound.s"
