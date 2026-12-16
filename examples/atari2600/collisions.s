; Collisions: a player in a maze, stopped by the walls, catching the ball.
; The TIA latches every overlap of two objects' pixels as it draws: CXP0FB bit 7 is player 0
; against the playfield, bit 6 player 0 against the ball. The program reads them after the
; picture, in the overscan: a wall puts the player back where it was, the ball moves elsewhere
; and changes the background's colour. CXCLR clears the latches for the next frame. The kernel
; draws each row twice (two lines), so it has the time for the walls, the player and the ball.
;
;   necro -t atari2600 -o collisions.bin examples/atari2600/collisions.s

p0x     = $80
p0y     = $81                   ; in rows of 2 lines, counted up from the bottom
old_x   = $82
old_y   = $83
ball_x  = $84
ball_y  = $85
gfx     = $86                   ; the kernel's next graphic
caught  = $87                   ; balls caught
bump    = $88                   ; frames left of the red flash after hitting a wall
rand    = $89

ROWS      = 96
HEIGHT    = 8                   ; ship rows (16 lines)
BALL_ROWS = 2                   ; the ball is 4 lines tall
TOP_BAND  = ROWS / 4            ; walls are given per 4 rows (8 lines): bands 24 (top) to 0

.org $F000

reset:
    SEI
    CLD
    LDX #0
    TXA
.clear:
    DEX
    TXS
    PHA
    BNE .clear

    LDA #24
    STA p0x
    LDA #10
    STA p0y
    LDA #$5A
    STA rand                    ; the random generator's seed: anything but 0
    JSR new_ball
    LDA #$F0
    STA PF0                     ; the side walls, 16 pixels thick on both sides
    LDA #%00100001
    STA CTRLPF                  ; a reflected playfield, and a ball 4 pixels wide
    LDA #$0C
    STA COLUPF                  ; the walls and the ball (the ball uses the playfield's colour)

frame:
    LDA #2
    STA VBLANK
    STA VSYNC
    STA WSYNC
    STA WSYNC
    STA WSYNC
    LDA #0
    STA VSYNC

    LDA #43
    STA TIM64T

    JSR move_player
    ; the colours: the player flashes red after a bump, the background counts the balls
    LDA #$1E
    LDX bump
    BEQ .colour
    DEC bump
    LDA #$46
.colour:
    STA COLUP0
    LDA caught
    ASL
    ASL
    ASL
    ASL
    ORA #$02
    STA COLUBK

    LDA p0x
    LDX #0
    JSR pos_object
    LDA ball_x
    LDX #4                      ; RESBL and HMBL are 4 after RESP0 and HMP0
    JSR pos_object
    STA WSYNC
    STA HMOVE

    ; the top band's walls before the first line, so its writes come in time
    LDA walls_pf1 + TOP_BAND
    STA PF1
    LDA walls_pf2 + TOP_BAND
    STA PF2
    LDY #ROWS

.wait_vblank:
    LDA INTIM
    BNE .wait_vblank
    STA HMCLR
    TAX                         ; A = X = 0: no player and no ball in the top row
    STA WSYNC
    STA VBLANK
    JMP .first

    ; ---- 96 rows of 2 lines. The first line writes the graphics and the walls and works out
    ; the player for the next row; the second works out the ball.
.row:
    STA WSYNC
.first:
    STA GRP0
    STX ENABL                   ; bit 1 turns the ball on
    TYA
    LSR
    LSR
    TAX                         ; the band of this row
    LDA walls_pf1,X
    STA PF1                     ; before the TIA draws PF1 (cycle 28)
    LDA walls_pf2,X
    STA PF2                     ; and PF2 (cycle 33)
    DEY
    TYA
    SEC
    SBC p0y
    CMP #HEIGHT
    BCC .player
    LDA #0
    BEQ .no_player
.player:
    TAX
    LDA ship,X
.no_player:
    STA WSYNC
    STA gfx
    LDX #0
    TYA
    SEC
    SBC ball_y
    CMP #BALL_ROWS
    BCS .no_ball
    LDX #2
.no_ball:
    LDA gfx
    CPY #0
    BNE .row

    STA WSYNC
    LDA #2
    STA VBLANK
    LDA #35
    STA TIM64T
    LDA #0
    STA GRP0
    STA ENABL

    ; ---- the collisions of this frame
    BIT CXP0FB                  ; N = bit 7: player 0 and the playfield, V = bit 6: and the ball
    BPL .no_wall
    LDA old_x
    STA p0x
    LDA old_y
    STA p0y
    LDA #8
    STA bump
.no_wall:
    BIT CXP0FB
    BVC .no_catch
    INC caught
    JSR new_ball
.no_catch:
    STA CXCLR

.wait_overscan:
    LDA INTIM
    BNE .wait_overscan
    STA WSYNC
    JMP frame

; Remembers the position, then moves by the joystick (SWCHA bits 7-4: right, left, down, up,
; 0 while pressed). No bounds: the walls stop the player.
move_player:
    LDA p0x
    STA old_x
    LDA p0y
    STA old_y
    LDA SWCHA
    ASL
    BCS .no_right
    INC p0x
.no_right:
    ASL
    BCS .no_left
    DEC p0x
.no_left:
    ASL
    BCS .no_down
    DEC p0y
.no_down:
    ASL
    BCS .no_up
    INC p0y
.no_up:
    RTS

; The ball somewhere new: x 16-135, row 12-75.
new_ball:
    JSR random
    AND #$7F
    CMP #120
    BCC .x
    SBC #64                     ; C = 1 here
.x:
    CLC
    ADC #16
    STA ball_x
    JSR random
    AND #$3F
    CLC
    ADC #12
    STA ball_y
    RTS

; An 8-bit Galois LFSR: shifts rand right, folding the bit that falls out back in with $B4.
random:
    LDA rand
    LSR
    BCC .done
    EOR #$B4
.done:
    STA rand
    RTS

; Puts object X (0 = P0, 1 = P1, 2 = M0, 3 = M1, 4 = ball) at pixel A and sets its fine motion.
pos_object:
    SEC
    STA WSYNC
.div:
    SBC #15
    BCS .div
    EOR #7
    ASL
    ASL
    ASL
    ASL
    STA.w HMP0,X
    STA RESP0,X
    RTS

; The ship, bottom row first.
ship:
    .db %00111100
    .db %01111110
    .db %11011011
    .db %11111111
    .db %11111111
    .db %11011011
    .db %01111110
    .db %00111100

; The maze, bottom band first, for the left half (the right half mirrors it).
walls_pf1:
    .db $FF, $00, $00, $00, $0F, $00, $00, $00, $00, $00, $C0, $C0, $C0
    .db $C0, $00, $00, $00, $00, $00, $0F, $00, $00, $00, $00, $FF
walls_pf2:
    .db $FF, $00, $00, $00, $00, $00, $00, $F0, $00, $00, $00, $00, $00
    .db $00, $00, $00, $F0, $00, $00, $00, $00, $00, $00, $00, $FF

.goto $FFFC
    .dw reset, reset
