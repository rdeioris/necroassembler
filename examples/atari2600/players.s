; Players: two ships moved with the joysticks, placed with RESP0/RESP1 and fine-tuned with HMOVE.
; The TIA has no X register for its objects: a write to RESPx puts the player where the beam is,
; to within 15 pixels (5 CPU cycles of a delay loop), and HMOVE then moves it by -8..+7 pixels
; from HMPx. The kernel counts the lines down and gives each player its graphic when the line
; is inside it. Player 0 faces the way it last moved (REFP0); player 1 is drawn twice as wide.
;
;   necro -t atari2600 -o players.bin examples/atari2600/players.s

x0      = $80                   ; horizontal positions, 0-159
x1      = $81
y0      = $82                   ; the line of each ship's bottom row, counted up from the bottom
y1      = $83
gfx0    = $84                   ; the kernel's next graphics
facing  = $85                   ; REFP0's value: 0 right, 8 left

HEIGHT  = 10                    ; ship rows
LINES   = 192
X_MAX   = 152                   ; 160 minus the 8-pixel ship
X1_MAX  = 144                   ; player 1 is 16 pixels wide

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

    LDA #40
    STA x0
    LDA #110
    STA x1
    LDA #90
    STA y0
    STA y1
    LDA #$1E
    STA COLUP0                  ; yellow
    LDA #$9C
    STA COLUP1                  ; light blue
    LDA #$02
    STA COLUBK                  ; dark grey
    LDA #%00000101
    STA NUSIZ1                  ; player 1: one copy, double width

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
    STA TIM64T                  ; 37 lines of vertical blank

    JSR move_players

    ; Place both players: each takes a line (pos_object waits for WSYNC), then one HMOVE right at
    ; the start of a line applies both fine motions.
    LDA x0
    LDX #0
    JSR pos_object
    LDA x1
    LDX #1
    JSR pos_object
    STA WSYNC
    STA HMOVE                   ; must be the first write of the line
    LDA facing
    STA REFP0

    LDY #LINES                  ; the line counter, from the top
    LDX #0                      ; no graphics on the first line

.wait_vblank:
    LDA INTIM
    BNE .wait_vblank
    STA HMCLR                   ; (24 cycles after HMOVE are long gone)
    STA WSYNC
    STA VBLANK                  ; A = 0: the beam is on
    LDA #0

    ; ---- 192 lines. Each iteration works out the next line's graphics, then writes them right
    ; after WSYNC, before the beam reaches the picture (cycle 22).
.line:
    STA WSYNC
    STA GRP0                    ; A = player 0's graphic
    STX GRP1                    ; X = player 1's
    DEY
    BEQ .kernel_done
    ; player 0: is this line within HEIGHT of y0?
    TYA
    SEC
    SBC y0
    CMP #HEIGHT
    BCC .draw0
    LDA #0
    BEQ .p1
.draw0:
    TAX
    LDA ship,X
.p1:
    STA gfx0
    ; player 1
    LDX #0
    TYA
    SEC
    SBC y1
    CMP #HEIGHT
    BCS .done1
    TAX
    LDA ship,X
    TAX
.done1:
    LDA gfx0
    JMP .line

.kernel_done:
    LDA #2
    STA VBLANK
    LDA #35
    STA TIM64T                  ; 30 lines of overscan
    LDA #0
    STA GRP0
    STA GRP1
.wait_overscan:
    LDA INTIM
    BNE .wait_overscan
    STA WSYNC
    JMP frame

; The joysticks, from SWCHA: player 0 in bits 7-4, player 1 in bits 3-0, each with right, left,
; down and up in that order from the high bit, 0 while pressed.
move_players:
    LDA SWCHA
    ASL                         ; C = right (player 0)
    BCS .no_right0
    LDX x0
    CPX #X_MAX
    BCS .no_right0
    INC x0
    LDX #0
    STX facing
.no_right0:
    ASL                         ; left
    BCS .no_left0
    LDX x0
    BEQ .no_left0
    DEC x0
    LDX #8
    STX facing                  ; REFP0 bit 3: mirror the ship
.no_left0:
    ASL                         ; down
    BCS .no_down0
    LDX y0
    CPX #2
    BCC .no_down0
    DEC y0
.no_down0:
    ASL                         ; up
    BCS .no_up0
    LDX y0
    CPX #LINES - HEIGHT
    BCS .no_up0
    INC y0
.no_up0:
    ASL                         ; player 1: right
    BCS .no_right1
    LDX x1
    CPX #X1_MAX
    BCS .no_right1
    INC x1
.no_right1:
    ASL
    BCS .no_left1
    LDX x1
    BEQ .no_left1
    DEC x1
.no_left1:
    ASL
    BCS .no_down1
    LDX y1
    CPX #2
    BCC .no_down1
    DEC y1
.no_down1:
    ASL
    BCS .no_up1
    LDX y1
    CPX #LINES - HEIGHT
    BCS .no_up1
    INC y1
.no_up1:
    RTS

; Puts object X (0 = P0, 1 = P1, 2 = M0, 3 = M1, 4 = ball) at pixel A (0-159) and sets its fine
; motion for the next HMOVE. The loop takes 5 cycles, 15 pixels, per 15 of A; what is left
; (-15..-1) becomes the HMxx value, its high nibble, signed, a move to the left being positive.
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
    STA.w HMP0,X                ; the 5-cycle absolute form: part of the timing
    STA RESP0,X                 ; the coarse position
    RTS

; The ship, bottom row first (the kernel counts down), drawn facing right.
ship:
    .db %00000000
    .db %01100110
    .db %11111111
    .db %01111110
    .db %00111100
    .db %11111111
    .db %00111100
    .db %00011000
    .db %00011000
    .db %00000000

.goto $FFFC
    .dw reset, reset
