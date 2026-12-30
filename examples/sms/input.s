; Input: controller 1's D-pad and buttons light up when pressed, and a ball follows the D-pad.
; Reads I/O port $DC once a frame (bits 0-5: up, down, left, right, button 1, button 2; 0 means
; pressed) and counts presses of the console's Pause button, which raises the NMI at $0066.
; A lit lamp is the same tiles drawn with the sprite palette: bit 11 of a name table entry.
;
;   necro -t sms -o input.sms examples/sms/input.s

NAMES   = $3800
SAT     = $3F00
LAMP    = 64                    ; tiles: the font is 0-58, then a 16x16 lamp (64-67) and the ball
BALL    = 68

; RAM
pressed = $C000                 ; buttons held this frame, 1 = pressed
pauses  = $C001                 ; Pause presses, in BCD
ball_x  = $C002
ball_y  = $C003
stride  = $C004

.org $0 $7FFF
.cartridge

; ---------------------------------------------------------------- vectors
        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $38                       ; frame interrupt
        PUSH AF
        IN A,(VDPCTRL)          ; acknowledge
        POP AF
        EI
        RETI

; The Pause button is wired to the Z80's NMI: it cannot be masked, and it is edge-triggered, so
; holding the button calls this once. Only RAM is touched here: an NMI can arrive between the
; two bytes of a VDP command, and writing to the VDP then would break the main program's.
.goto $66
        PUSH AF
        LD A,(pauses)
        ADD A,1
        DAA                     ; keep it decimal: 09 + 1 = 10
        LD (pauses),A
        POP AF
        RETN                    ; RETN restores the interrupt state saved by the NMI

; ---------------------------------------------------------------- main
main:
        XOR A
        LD (pauses),A           ; before anything else: Pause may be pressed at any moment
        CALL vdp_init

        XOR A
        OUT (VDPCTRL),A
        LD A,CMD_CRAM
        OUT (VDPCTRL),A
        LD HL,palette
        LD BC,32<<8 | VDPDATA
        OTIR

        LD HL,0
        CALL vram_write
        LD D,1
        CALL load_font
        LD HL,LAMP*32           ; the lamp, 16x16: left column (tiles 64, 65), then the right
        CALL vram_write
        LD HL,lamp
        LD B,16
        LD DE,8
        CALL chunky_to_planar
        LD HL,lamp+4
        LD B,16
        LD DE,8
        CALL chunky_to_planar
        LD HL,ball              ; the ball, tile 68, right after
        LD B,8
        LD DE,4
        CALL chunky_to_planar

        LD HL,texts
        CALL print_texts

        LD A,124                ; the ball in the middle
        LD (ball_x),A
        LD A,92
        LD (ball_y),A
        XOR A
        LD (pressed),A
        CALL draw               ; everything drawn once before the display goes on

        IN A,(VDPCTRL)          ; clear the frame interrupt flagged while the display was off:
                                ; with it pending, the interrupt would come at once, mid-picture
        LD A,$E0                ; display and frame interrupt on
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI

loop:   HALT                    ; vertical blank: draw what the last frame read
        CALL draw

        IN A,(JOY1)             ; bits 0-5: controller 1, 0 = pressed
        CPL                     ; now 1 = pressed
        AND $3F                 ; bits 6-7 belong to controller 2
        LD (pressed),A

        LD HL,ball_x            ; move the ball 2 pixels a frame, inside the screen
        LD B,A
        BIT 2,B                 ; left
        JR Z,.nl
        LD A,(HL)
        CP 10
        JR C,.nl
        DEC (HL)
        DEC (HL)
.nl:    BIT 3,B                 ; right
        JR Z,.nr
        LD A,(HL)
        CP 246
        JR NC,.nr
        INC (HL)
        INC (HL)
.nr:    INC HL                  ; ball_y
        BIT 0,B                 ; up
        JR Z,.nu
        LD A,(HL)
        CP 2
        JR C,.nu
        DEC (HL)
        DEC (HL)
.nu:    BIT 1,B                 ; down
        JR Z,loop
        LD A,(HL)
        CP 182
        JR NC,loop
        INC (HL)
        INC (HL)
        JR loop

; Lamps, Pause count and ball: about 60 VRAM writes, in the vertical blank.
draw:
        LD A,(pressed)
        LD C,A
        LD HL,lamps
        LD B,6
.lamp:  LD E,(HL)               ; this lamp's place in the name table
        INC HL
        LD D,(HL)
        INC HL
        RRC C                   ; its button's bit into the carry
        SBC A,A                 ; $FF if pressed, $00 if not
        AND $08                 ; bit 11 of the entry (bit 3 of its high byte): sprite palette
        CALL draw_lamp
        DJNZ .lamp

        LD HL,NAMES + (18*32+22)*2 ; the Pause count: two BCD digits
        CALL vram_write
        LD A,(pauses)
        RRCA
        RRCA
        RRCA
        RRCA
        CALL digit
        LD A,(pauses)
        CALL digit

        LD HL,SAT               ; sprite 0: the ball. Y, then $D0 to end the list
        CALL vram_write
        LD A,(ball_y)
        OUT (VDPDATA),A
        LD A,$D0
        OUT (VDPDATA),A
        LD HL,SAT+$80           ; X and tile
        CALL vram_write
        LD A,(ball_x)
        OUT (VDPDATA),A
        LD A,BALL
        OUT (VDPDATA),A
        RET

; A = low nibble: writes its digit's name table entry
digit:  AND $0F
        ADD A,'0'-32
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        RET

; DE = name table address of the top left corner, A = the entries' high byte
draw_lamp:
        PUSH BC
        PUSH HL
        LD B,A
        EX DE,HL
        CALL vram_write         ; top row: tiles 64 and 66
        LD A,LAMP
        OUT (VDPDATA),A
        LD A,B
        OUT (VDPDATA),A
        LD A,LAMP+2
        OUT (VDPDATA),A
        LD A,B
        OUT (VDPDATA),A
        LD DE,64                ; one row down (32 entries of 2 bytes)
        ADD HL,DE
        CALL vram_write         ; bottom row: tiles 65 and 67
        LD A,LAMP+1
        OUT (VDPDATA),A
        LD A,B
        OUT (VDPDATA),A
        LD A,LAMP+3
        OUT (VDPDATA),A
        LD A,B
        OUT (VDPDATA),A
        POP HL
        POP BC
        RET

; ---------------------------------------------------------------- VDP routines

vdp_registers:
        .db $04,CMD_REG|0
        .db $80,CMD_REG|1
        .db $FF,CMD_REG|2
        .db $FF,CMD_REG|3
        .db $FF,CMD_REG|4
        .db $FF,CMD_REG|5
        .db $FB,CMD_REG|6
        .db $00,CMD_REG|7
        .db $00,CMD_REG|8
        .db $00,CMD_REG|9
        .db $FF,CMD_REG|10
vdp_registers_end:

vdp_init:
        IN A,(VDPCTRL)
        LD HL,vdp_registers
        LD BC,(vdp_registers_end-vdp_registers)<<8 | VDPCTRL
        OTIR
        LD HL,0
        CALL vram_write
        LD BC,$4000
.clear: XOR A
        OUT (VDPDATA),A
        DEC BC
        LD A,B
        OR C
        JR NZ,.clear
        LD HL,SAT
        CALL vram_write
        LD A,$D0
        OUT (VDPDATA),A
        RET

vram_write:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OR CMD_VRAM
        OUT (VDPCTRL),A
        RET

print_texts:
.next:  LD E,(HL)
        INC HL
        LD D,(HL)
        INC HL
        LD A,D
        OR E
        RET Z
        EX DE,HL
        CALL vram_write
        EX DE,HL
.char:  LD A,(HL)
        INC HL
        OR A
        JR Z,.next
        SUB 32
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        JR .char

load_font:
        LD HL,font
        LD BC,59*8
.row:   PUSH BC
        LD E,(HL)
        INC HL
        LD C,D
        LD B,4
.plane: XOR A
        RRC C
        JR NC,.zero
        LD A,E
.zero:  OUT (VDPDATA),A
        DJNZ .plane
        POP BC
        DEC BC
        LD A,B
        OR C
        JR NZ,.row
        RET

; One hex digit per pixel to planar rows (see video.s). HL = source, B = rows, DE = row stride.
chunky_to_planar:
        LD (stride),DE
.row:   PUSH BC
        LD C,1
.plane: PUSH HL
        LD B,4
.pair:  LD A,(HL)
        INC HL
        LD D,A
        LD A,C
        RLCA
        RLCA
        RLCA
        RLCA
        AND D
        ADD A,$FF
        RL E
        LD A,D
        AND C
        ADD A,$FF
        RL E
        DJNZ .pair
        LD A,E
        OUT (VDPDATA),A
        POP HL
        SLA C
        BIT 4,C
        JR Z,.plane
        LD DE,(stride)
        ADD HL,DE
        POP BC
        DJNZ .row
        RET

; ---------------------------------------------------------------- data

palette:
        ; background: lamps off are grey (2-4)
        .db $10, $3F, $00, $15, $2A, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00
        ; sprites: lamps on are green (2-4); the ball is 5-7
        .db $10, $3F, $04, $0C, $3F, $3F, $0F, $07, $00, $00, $00, $00, $00, $00, $00, $00

lamps:  ; name table addresses, in the order of the bits of port $DC
        .dw NAMES + (8*32+6)*2  ; up
        .dw NAMES + (14*32+6)*2 ; down
        .dw NAMES + (11*32+3)*2 ; left
        .dw NAMES + (11*32+9)*2 ; right
        .dw NAMES + (11*32+20)*2 ; button 1
        .dw NAMES + (11*32+24)*2 ; button 2

lamp:   ; 16x16, colours 2 (rim), 3 (body), 4 (highlight)
        .db $00, $00, $02, $22, $22, $20, $00, $00    ; .....222222.....
        .db $00, $02, $23, $33, $33, $32, $20, $00    ; ...2233333322...
        .db $00, $23, $34, $43, $33, $33, $32, $00    ; ..233443333332..
        .db $02, $34, $44, $33, $33, $33, $33, $20    ; .23444333333332.
        .db $02, $34, $43, $33, $33, $33, $33, $20    ; .23443333333332.
        .db $23, $34, $33, $33, $33, $33, $33, $32    ; 2334333333333332
        .db $23, $33, $33, $33, $33, $33, $33, $32    ; 2333333333333332
        .db $23, $33, $33, $33, $33, $33, $33, $32    ; 2333333333333332
        .db $23, $33, $33, $33, $33, $33, $33, $32    ; 2333333333333332
        .db $23, $33, $33, $33, $33, $33, $33, $32    ; 2333333333333332
        .db $23, $33, $33, $33, $33, $33, $33, $32    ; 2333333333333332
        .db $02, $33, $33, $33, $33, $33, $33, $20    ; .23333333333332.
        .db $02, $33, $33, $33, $33, $33, $33, $20    ; .23333333333332.
        .db $00, $23, $33, $33, $33, $33, $32, $00    ; ..233333333332..
        .db $00, $02, $23, $33, $33, $32, $20, $00    ; ...2233333322...
        .db $00, $00, $02, $22, $22, $20, $00, $00    ; .....222222.....

ball:
        .db $00, $66, $66, $00
        .db $06, $55, $66, $60
        .db $65, $56, $66, $67
        .db $66, $66, $66, $67
        .db $66, $66, $66, $77
        .db $66, $66, $66, $77
        .db $06, $66, $77, $70
        .db $00, $77, $77, $00

texts:
        .dw NAMES + (2*32+6)*2
        .asciiz "INPUT: CONTROLLER 1"
        .dw NAMES + (4*32+3)*2
        .asciiz "I/O PORT DC, 0 = PRESSED"
        .dw NAMES + (14*32+21)*2
        .asciiz "1"
        .dw NAMES + (14*32+25)*2
        .asciiz "2"
        .dw NAMES + (18*32+7)*2
        .asciiz "PAUSE PRESSED: 00"
        .dw NAMES + (21*32+3)*2
        .asciiz "THE BALL FOLLOWS THE D-PAD"
        .dw 0

; our own 5x7 font in 8x8 cells, ASCII 32 to 90
font:
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $10, $10, $10, $10, $00, $10, $00
        .db $28, $28, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $10, $20, $00, $00, $00, $00, $00
        .db $08, $10, $20, $20, $20, $10, $08, $00
        .db $20, $10, $08, $08, $08, $10, $20, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $10, $10, $7C, $10, $10, $00, $00
        .db $00, $00, $00, $00, $30, $10, $20, $00
        .db $00, $00, $00, $7C, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $30, $30, $00
        .db $00, $04, $08, $10, $20, $40, $00, $00
        .db $38, $44, $4C, $54, $64, $44, $38, $00
        .db $10, $30, $10, $10, $10, $10, $38, $00
        .db $38, $44, $04, $08, $10, $20, $7C, $00
        .db $7C, $08, $10, $08, $04, $44, $38, $00
        .db $08, $18, $28, $48, $7C, $08, $08, $00
        .db $7C, $40, $78, $04, $04, $44, $38, $00
        .db $18, $20, $40, $78, $44, $44, $38, $00
        .db $7C, $04, $08, $10, $20, $20, $20, $00
        .db $38, $44, $44, $38, $44, $44, $38, $00
        .db $38, $44, $44, $3C, $04, $08, $30, $00
        .db $00, $30, $30, $00, $30, $30, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $7C, $00, $7C, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $38, $44, $04, $08, $10, $00, $10, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $38, $44, $44, $7C, $44, $44, $44, $00
        .db $78, $44, $44, $78, $44, $44, $78, $00
        .db $38, $44, $40, $40, $40, $44, $38, $00
        .db $78, $44, $44, $44, $44, $44, $78, $00
        .db $7C, $40, $40, $78, $40, $40, $7C, $00
        .db $7C, $40, $40, $78, $40, $40, $40, $00
        .db $38, $44, $40, $5C, $44, $44, $3C, $00
        .db $44, $44, $44, $7C, $44, $44, $44, $00
        .db $38, $10, $10, $10, $10, $10, $38, $00
        .db $1C, $08, $08, $08, $08, $48, $30, $00
        .db $44, $48, $50, $60, $50, $48, $44, $00
        .db $40, $40, $40, $40, $40, $40, $7C, $00
        .db $44, $6C, $54, $54, $44, $44, $44, $00
        .db $44, $44, $64, $54, $4C, $44, $44, $00
        .db $38, $44, $44, $44, $44, $44, $38, $00
        .db $78, $44, $44, $78, $40, $40, $40, $00
        .db $38, $44, $44, $44, $54, $48, $34, $00
        .db $78, $44, $44, $78, $50, $48, $44, $00
        .db $3C, $40, $40, $38, $04, $04, $78, $00
        .db $7C, $10, $10, $10, $10, $10, $10, $00
        .db $44, $44, $44, $44, $44, $44, $38, $00
        .db $44, $44, $44, $44, $44, $28, $10, $00
        .db $44, $44, $44, $54, $54, $54, $28, $00
        .db $44, $44, $28, $10, $28, $44, $44, $00
        .db $44, $44, $28, $10, $10, $10, $10, $00
        .db $7C, $04, $08, $10, $20, $40, $7C, $00
