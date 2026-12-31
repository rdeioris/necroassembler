; Sprite: a ball bounces around the screen, 32x32 pixels in two hardware sprites.
; A sprite is a column 16 pixels wide and up to 32 tiles high. Wider pictures are sprites side by side, and
; chaining the second to the first makes it follow: only the first has a position to move.
;
;   necro -t neogeo -o sprite.neo examples/neogeo/sprite.s

BALL            equ     1                       ; sprites 1 and 2 (0 is best left alone)
SIZE            equ     32
CHAINED         equ     $40                     ; SCB3's bit: at the right of the sprite before

ball_x          equ     RAMSTART
ball_y          equ     RAMSTART+2
step_x          equ     RAMSTART+4
step_y          equ     RAMSTART+6

                dc.l    $10F300, $C00402        ; the stack, and the system ROM's start
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge start
                .cartridge_name "SPRITE"

start:          lea     palette(pc),a0
                lea     PALETTES+1*32,a1
                moveq   #16-1,d0
.colour:        move.w  (a0)+,(a1)+
                dbra    d0,.colour
                move.w  #$0135,BACKDROP

; The tiles: SCB1 has 64 words a sprite, two a tile: its number, then its palette and flips. The image is cut
; into tiles row by row, so the left column has the ball's first and third.
                move.w  #1,REG_VRAMMOD          ; a word on after each write
                lea     REG_VRAMRW,a1
                move.w  #SCB1+BALL*64,REG_VRAMADDR
                move.w  #ball_tiles>>7,d0       ; 128 bytes a tile
                move.w  #1<<8,d1                ; palette 1
                move.w  d0,(a1)
                nop                             ; the video chip needs 12 clocks between two writes
                move.w  d1,(a1)
                addq.w  #2,d0
                move.w  d0,(a1)
                nop
                move.w  d1,(a1)
                move.w  #SCB1+(BALL+1)*64,REG_VRAMADDR
                subq.w  #1,d0
                move.w  d0,(a1)
                nop
                move.w  d1,(a1)
                addq.w  #2,d0
                move.w  d0,(a1)
                nop
                move.w  d1,(a1)

; Their size on the screen: SCB2's $0FFF is full width and height.
                move.w  #SCB2+BALL,REG_VRAMADDR
                move.w  #$0FFF,(a1)
                nop
                move.w  #$0FFF,(a1)
; The second is chained; its height and position are the first's.
                move.w  #SCB3+BALL+1,REG_VRAMADDR
                move.w  #CHAINED,(a1)

                move.w  #40,ball_x
                move.w  #30,ball_y
                move.w  #2,step_x
                move.w  #1,step_y
                move.w  #$2000,sr
.forever:       stop    #$2000
                bra.s   .forever

vblank:         move.w  #4,REG_IRQACK
                move.b  d0,REG_DIPSW            ; feed the watchdog

; The line is counted from the bottom of a 512-line space: SCB3 has 496 - Y, then the height in tiles. SCB4
; has X. Both are 9 bits at the top of the word. The blank is the time to write them.
                move.w  #$200,REG_VRAMMOD       ; from SCB3 to SCB4
                move.w  #SCB3+BALL,REG_VRAMADDR
                move.w  #496,d0
                sub.w   ball_y,d0
                lsl.w   #7,d0
                or.w    #SIZE/16,d0
                move.w  d0,REG_VRAMRW
                move.w  ball_x,d0
                lsl.w   #7,d0
                move.w  d0,REG_VRAMRW

; Where it will be next frame: at an edge, it turns.
                move.w  ball_x,d0
                add.w   step_x,d0
                move.w  d0,ball_x
                beq.s   .turn_x
                cmp.w   #320-SIZE,d0
                bne.s   .y
.turn_x:        neg.w   step_x
.y:             move.w  ball_y,d0
                add.w   step_y,d0
                move.w  d0,ball_y
                beq.s   .turn_y
                cmp.w   #224-SIZE,d0
                bne.s   .done
.turn_y:        neg.w   step_y
.done:          rte

fault:          bra.s   fault                   ; the watchdog resets the machine

palette:        dc.w    $8000, $0FEA, $0FC6, $0FA4, $0E82, $0C61, $0A40, $0830
                dc.w    $0410, $8000, $8000, $8000, $8000, $8000, $8000, $8000

                .crom
                .fill   128                     ; tile 0 stays empty
ball_tiles:     .tiles  "ball.bmp"
