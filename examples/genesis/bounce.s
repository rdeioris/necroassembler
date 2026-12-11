; Bounce: a 16x16 ball, one hardware sprite, bounces around a black screen.
; The VDP draws sprites from a table in video RAM; each frame, in the vertical blank, the
; program writes the ball's entry there: its position, size and first tile.
;
;   necro -t genesis -o bounce.md examples/genesis/bounce.s

SPRITES         equ     $F000           ; the sprite attribute table in VRAM (register 5)
BALL_TILE       equ     1               ; the ball's four tiles: 1-4 (tile 0 stays empty)
SCREEN_W        equ     320
SCREEN_H        equ     224
BALL_SIZE       equ     16

; The 68000's vector table: the stack, the first instruction, then the exceptions.
                dc.l    $00FFFE00, start
                dcb.l   62, start
                .cartridge
                .cartridge_title "NECROASSEMBLER BOUNCE"

start:          move.w  #$2700,sr               ; no interrupts
                move.b  IO_VERSION,d0           ; TMSS: consoles that have it want 'SEGA'
                andi.b  #$0F,d0                 ; written before the VDP answers
                beq.s   .no_tmss
                move.l  #'SEGA',TMSS
.no_tmss:       lea     VDP_DATA,a5             ; a5: the data port
                lea     VDP_CTRL,a6             ; a6: the control port
                move.w  (a6),d0                 ; reading the status clears a half-written command

; The VDP's registers: a word $8000 | register << 8 | value each.
                lea     vdp_registers(pc),a0
                moveq   #(vdp_registers_end-vdp_registers)/2-1,d1
.reg:           move.w  (a0)+,(a6)
                dbra    d1,.reg

; Clear the 64 KB of video RAM: every tile, both planes and the sprite table become 0.
                move.l  #$40000000,(a6)         ; VRAM write at 0
                moveq   #0,d0
                move.w  #$10000/4-1,d1
.clear:         move.l  d0,(a5)
                dbra    d1,.clear

; Colours: CRAM write at 0, palette 0. Colour 0 is the backdrop, black.
                move.l  #$C0000000,(a6)
                lea     palette(pc),a0
                moveq   #5-1,d1
.colour:        move.w  (a0)+,(a5)
                dbra    d1,.colour

; The ball's tiles: VRAM write at BALL_TILE * 32 ($20), 4 tiles of 32 bytes.
                move.l  #$40000000|((BALL_TILE*32)<<16),(a6)
                lea     ball_tiles(pc),a0
                moveq   #4*8-1,d1
.tile:          move.l  (a0)+,(a5)
                dbra    d1,.tile

                move.w  #$8144,(a6)             ; register 1: display on

                move.w  #40,d6                  ; d6, d7: the ball's x and y on screen
                move.w  #30,d7
                moveq   #2,d4                   ; d4, d5: its step a frame
                moveq   #1,d5

; ---------------------------------------------------------------------------------------------
; Every frame: wait for the vertical blank, write the sprite, then move the ball.
; ---------------------------------------------------------------------------------------------
main:           bsr     vsync
                bsr     draw_ball
                bsr     move_ball
                bra     main

; vsync: return at the start of the next vertical blank (status bit 3).
vsync:          move.w  (a6),d0
                btst    #3,d0
                bne.s   vsync                   ; still in the last one: wait for it to end
.wait:          move.w  (a6),d0
                btst    #3,d0
                beq.s   .wait
                rts

; draw_ball: sprite 0's entry, 4 words. The VDP counts positions from 128, so 128,128 is the
; top left corner of the screen.
draw_ball:      move.l  #$40000000|((SPRITES&$3FFF)<<16)|(SPRITES>>14),(a6)  ; VRAM write at SPRITES
                move.w  d7,d0
                addi.w  #128,d0
                move.w  d0,(a5)                 ; y + 128
                move.w  #$0500,(a5)             ; size: 2x2 tiles; link 0: the last sprite
                move.w  #BALL_TILE,(a5)         ; palette 0, no flip, first tile
                move.w  d6,d0
                addi.w  #128,d0
                move.w  d0,(a5)                 ; x + 128
                rts

; move_ball: add the steps; at an edge, turn the step around and take it back.
move_ball:      add.w   d4,d6
                cmpi.w  #SCREEN_W-BALL_SIZE,d6
                bls.s   .x_ok                   ; 0 <= x <= 304 (unsigned: below 0 is huge)
                neg.w   d4
                add.w   d4,d6
.x_ok:          add.w   d5,d7
                cmpi.w  #SCREEN_H-BALL_SIZE,d7
                bls.s   .y_ok
                neg.w   d5
                add.w   d5,d7
.y_ok:          rts

; ---------------------------------------------------------------------------------------------
vdp_registers:  dc.w    $8004                   ; 0: no line interrupt
                dc.w    $8104                   ; 1: display off for now, Mega Drive mode
                dc.w    $8230                   ; 2: plane A at $C000
                dc.w    $8334                   ; 3: window at $D000
                dc.w    $8407                   ; 4: plane B at $E000
                dc.w    $8578                   ; 5: sprite table at $F000
                dc.w    $8700                   ; 7: backdrop: palette 0, colour 0
                dc.w    $8AFF                   ; 10: no line interrupt counter
                dc.w    $8B00                   ; 11: whole-screen scrolling
                dc.w    $8C81                   ; 12: 320 pixels wide (H40)
                dc.w    $8D3D                   ; 13: H-scroll table at $F400
                dc.w    $8F02                   ; 15: the address goes up by 2 after a write
                dc.w    $9001                   ; 16: planes of 64x32 tiles
                dc.w    $9100                   ; 17, 18: no window
                dc.w    $9200
vdp_registers_end:

; Colours are 0000BBB0GGG0RRR0: blue, green and red, each an even hex digit from 0 to E.
palette:        dc.w    $0000                   ; 0: black, the backdrop
                dc.w    $0006                   ; 1: dark red, the outline
                dc.w    $002E                   ; 2: red
                dc.w    $08EE                   ; 3: pale yellow, the shine
                dc.w    $000A                   ; 4: shade

; The ball, 4 bits a pixel: each hex digit is one pixel's colour, each long one row of a tile.
; A sprite's tiles go down each column first: top left, bottom left, top right, bottom right.
; tile 1: the top left quarter
ball_tiles:     dc.l    $00000011
                dc.l    $00001122
                dc.l    $00012233
                dc.l    $00122333
                dc.l    $01223332
                dc.l    $01223322
                dc.l    $12222222
                dc.l    $12222222
; tile 2: the bottom left quarter
                dc.l    $12222222
                dc.l    $12222222
                dc.l    $01222222
                dc.l    $01222222
                dc.l    $00122222
                dc.l    $00012222
                dc.l    $00001144
                dc.l    $00000011
; tile 3: the top right quarter
                dc.l    $11000000
                dc.l    $22110000
                dc.l    $22221000
                dc.l    $22222100
                dc.l    $22222210
                dc.l    $22222210
                dc.l    $22222221
                dc.l    $22222221
; tile 4: the bottom right quarter
                dc.l    $22222221
                dc.l    $22222241
                dc.l    $22222410
                dc.l    $22224410
                dc.l    $22444100
                dc.l    $44441000
                dc.l    $44110000
                dc.l    $11000000
