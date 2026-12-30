; Playfield: a walled field under a two-player score, drawn with the TIA's playfield.
; The playfield is 40 wide pixels made from PF0, PF1 and PF2, which the TIA draws on the left
; half of the line and, reflected, on the right. In score mode the left half takes player 0's
; colour and the right half player 1's; rewriting PF1 in the middle of the line gives each half
; its own digits. Player 0's score counts the seconds, player 1's the presses of the fire button.
;
;   necro -t atari2600 -o playfield.bin examples/atari2600/playfield.s

; ----------------------------------------------------------------------------------------------
; The RIOT's 128 bytes of RAM are at $80-$FF; the stack uses their top.
; ----------------------------------------------------------------------------------------------
.org $80
frames:     .rs 1               ; counts to 60: one second
score0:     .rs 1               ; BCD, 00-99
score1:     .rs 1
fire_was:   .rs 1               ; INPT4 bit 7 in the last frame (0 = pressed)
tens:       .rs 1               ; offsets of a score's digits in the font (digit * 5)
ones:       .rs 1
left:       .rs 5               ; PF1 for the left score, one byte per row, bottom row first
right:      .rs 5               ; PF1 for the right score
row:        .rs 1               ; build_digits' work
digit:      .rs 1

DIGIT_LINES = 4                 ; each row of a digit is 4 lines tall: 5 rows, 20 lines
BANDS       = 21                ; the field is 21 bands of 8 lines: 168 lines

; ----------------------------------------------------------------------------------------------
; A 4 KiB cartridge: the code starts at $F000.
; ----------------------------------------------------------------------------------------------
.org $F000

reset:
    SEI
    CLD
    ; clear $00-$FF: the TIA's registers and the RAM. S ends at $FF.
    LDX #0
    TXA
.clear:
    DEX
    TXS
    PHA
    BNE .clear

    LDA #$00
    STA COLUBK                  ; black background
    LDA #$46
    STA COLUP0                  ; red: player 0's score
    LDA #$86
    STA COLUP1                  ; blue: player 1's score

frame:
    ; ---- 3 lines of vertical sync
    LDA #2
    STA VBLANK                  ; the beam is off
    STA VSYNC
    STA WSYNC
    STA WSYNC
    STA WSYNC
    LDA #0
    STA VSYNC

    ; ---- 37 lines of vertical blank, timed by the RIOT: 43 * 64 = 2752 cycles = 36.2 lines
    LDA #43
    STA TIM64T

    JSR count_seconds
    JSR count_presses
    ; the digits of both scores, for the kernel
    LDA score0
    JSR digit_offsets
    LDX #left
    JSR build_digits
    LDA score1
    JSR digit_offsets
    LDX #right
    JSR build_digits

    LDA #%00000010
    STA CTRLPF                  ; score mode, no reflection: the halves take COLUP0 and COLUP1
    LDY #DIGIT_LINES * 5 - 1    ; the score's line counter

.wait_vblank:
    LDA INTIM
    BNE .wait_vblank
    STA WSYNC                   ; the 37th line ends
    STA VBLANK                  ; A = 0: the beam is on

    ; ---- 192 visible lines. Each ends with WSYNC, which holds the CPU until the next line.
    ; The score: 20 lines. X = the digit row of this line (Y / 4, bottom row first).
.score_line:
    TYA
    LSR
    LSR
    TAX
    LDA left,X
    STA PF1                     ; the left PF1, before the TIA draws it (colour clock 84)
    LDA right,X
    .repeat 10
    NOP                         ; wait for the TIA to finish the left PF1 (cycle 39)...
    .endrepeat
    STA PF1                     ; ...and rewrite it before the right one starts (cycle 54)
    STA WSYNC
    DEY
    BPL .score_line

    ; A gap of 4 lines, and the field's settings
    LDA #0
    STA PF1
    LDA #%00000001
    STA CTRLPF                  ; reflected, not in score mode
    LDA #$C4
    STA COLUPF                  ; green walls
    STA WSYNC
    STA WSYNC
    STA WSYNC
    STA WSYNC

    ; The field: 21 bands of 8 lines, the top band last in the tables.
    LDY #BANDS - 1
.band:
    LDX #8
.field_line:
    LDA field_pf0,Y
    STA PF0
    LDA field_pf1,Y
    STA PF1
    LDA field_pf2,Y
    STA PF2
    STA WSYNC
    DEX
    BNE .field_line
    DEY
    BPL .band

    ; ---- 30 lines of overscan: 35 * 64 = 2240 cycles = 29.5 lines
    LDA #2
    STA VBLANK
    LDA #35
    STA TIM64T
    LDA #0
    STA PF0                     ; nothing left over for the top of the next frame
    STA PF1
    STA PF2
.wait_overscan:
    LDA INTIM
    BNE .wait_overscan
    STA WSYNC
    JMP frame

; Adds 1 to player 0's score every 60 frames (one second on NTSC).
count_seconds:
    INC frames
    LDA frames
    CMP #60
    BNE .done
    LDA #0
    STA frames
    SED                         ; BCD: 09 + 1 = 10
    LDA score0
    CLC
    ADC #1
    STA score0
    CLD
.done:
    RTS

; Adds 1 to player 1's score when the fire button goes down. INPT4 bit 7 is 0 while it is held.
count_presses:
    LDA INPT4
    AND #$80
    CMP fire_was
    BEQ .done                   ; no change
    STA fire_was
    CMP #0
    BNE .done                   ; released
    SED
    LDA score1
    CLC
    ADC #1
    STA score1
    CLD
.done:
    RTS

; A = a BCD score; sets tens and ones to the font offsets of its digits (digit * 5).
digit_offsets:
    PHA
    AND #$0F
    STA ones
    ASL
    ASL                         ; * 4 (C = 0: the digit is at most 9)
    ADC ones
    STA ones                    ; * 5
    PLA
    AND #$F0                    ; tens * 16
    LSR
    LSR
    STA tens                    ; tens * 4
    LSR
    LSR                         ; tens (C = 0)
    ADC tens
    STA tens                    ; tens * 5
    RTS

; X = the zero page address of 5 bytes: fills them with the PF1 rows of the digits, bottom row
; first, the tens in the high nibble (PF1 draws its bit 7 first) and the ones in the low nibble.
build_digits:
    LDY #0
.row:
    STY row
    TYA
    CLC
    ADC tens
    TAY
    LDA font,Y
    AND #$F0
    STA digit
    LDA row
    CLC
    ADC ones
    TAY
    LDA font,Y
    AND #$0F
    ORA digit
    STA 0,X
    INX
    LDY row
    INY
    CPY #5
    BNE .row
    RTS

; The digits, 3 pixels wide in both nibbles, bottom row first (the kernels count down).
font:
    .db $EE, $AA, $AA, $AA, $EE ; 0
    .db $EE, $44, $44, $CC, $44 ; 1
    .db $EE, $88, $EE, $22, $EE ; 2
    .db $EE, $22, $66, $22, $EE ; 3
    .db $22, $22, $EE, $AA, $AA ; 4
    .db $EE, $22, $EE, $88, $EE ; 5
    .db $EE, $AA, $EE, $88, $EE ; 6
    .db $22, $22, $22, $22, $EE ; 7
    .db $EE, $AA, $EE, $AA, $EE ; 8
    .db $EE, $22, $EE, $AA, $EE ; 9

; The field, bottom band first. PF0 uses its high nibble, its bit 4 leftmost; PF1 draws bit 7
; first; PF2 bit 0 first. With reflection the right half mirrors the left.
field_pf0:
    .db $F0, $10, $10, $10, $10, $10, $10, $10, $10, $10, $10
    .db $10, $10, $10, $10, $10, $10, $10, $10, $10, $F0
field_pf1:
    .db $FF, $00, $00, $00, $38, $00, $00, $00, $00, $03, $03
    .db $03, $00, $00, $00, $00, $38, $00, $00, $00, $FF
field_pf2:
    .db $FF, $00, $00, $80, $80, $80, $00, $00, $00, $00, $F0
    .db $00, $00, $00, $00, $80, $80, $80, $00, $00, $FF

; ----------------------------------------------------------------------------------------------
; The vectors: RESET and IRQ/BRK (the 6507 has no NMI or IRQ pins; BRK still uses $FFFE).
; ----------------------------------------------------------------------------------------------
.goto $FFFC
    .dw reset, reset
