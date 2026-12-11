; Game Gear: a framed title in the LCD's 160x144 window, a 16-step gradient of 12-bit colours,
; a tone panned left and right by the stereo PSG and the Start button's lamp.
; The Game Gear shows only the middle of the VDP's 256x192 picture: pixels 48-207 of lines
; 24-167, name table columns 6-25 of rows 3-20. Its colour RAM holds 32 colours of 2 bytes,
; %----BBBBGGGGRRRR, and its PSG sends each channel to the left, the right or both speakers. The
; two lines of text outside the window are drawn but never shown: the debugger's name table has them.
;
;   necro -t sms -o gamegear.gg examples/sms/gamegear.s
;   necro-vm --target sms gamegear.gg --frames 600 --wav gamegear.wav

; The Game Gear's own ports:
;   $00  read: bit 7 Start (0 = pressed), 6 0 = Japanese, 5 0 = NTSC
;   $06  write: the PSG's stereo; bits 7-4 send noise, tone 2, 1, 0 to the left, bits 3-0 to the
;        right. $FF (everything to both sides) at power on
; Its CRAM is written as the Master System's, through the data port after a CMD_CRAM command, but
; two bytes a colour, low byte first: the even byte is held in a latch and the colour is stored
; when the odd byte comes, both at once.

NAMES   = $3800
SAT     = $3F00
SOLID   = 64                    ; tiles: the font is 0-58, then 16 filled with colours 0-15
FRAME   = SOLID+2
LAMP    = SOLID+3               ; off; SOLID+4 is lit
GRADIENT = $0800                ; name table entry high byte: the second palette (CRAM 16-31)
TEMPO   = 16                    ; frames per note
START_PORT = $00
STEREO  = $06

; RAM
wait    = $C000                 ; frames until the next note
note    = $C001                 ; 0-7
level   = $C002                 ; the tone's loudness 0-63
pan     = $C003                 ; what port $06 was given
start   = $C004                 ; port $00 as read this frame

.org $0 $7FFF
.cartridge
.cartridge_region 6             ; a Game Gear cartridge, export

; ---------------------------------------------------------------- vectors
        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $38
        PUSH AF
        IN A,(VDPCTRL)
        POP AF
        EI
        RETI

; no NMI: the Game Gear has no Pause button

; ---------------------------------------------------------------- main
main:
        LD A,$9F                ; silence the PSG
        OUT (PSG),A
        LD A,$BF
        OUT (PSG),A
        LD A,$DF
        OUT (PSG),A
        LD A,$FF
        OUT (PSG),A

        CALL vdp_init

        XOR A                   ; colours 0-15: 2 bytes each from the table
        OUT (VDPCTRL),A
        LD A,CMD_CRAM
        OUT (VDPCTRL),A
        LD HL,palette
        LD BC,32<<8 | VDPDATA
        OTIR
                                ; colours 16-31 follow (CRAM address 32): the gradient, made
        LD C,0                  ; here: red = i, green = i / 2, blue = 15 - i
.ramp:  LD A,C
        SRL A
        RLCA
        RLCA
        RLCA
        RLCA
        OR C
        OUT (VDPDATA),A         ; even byte %GGGGRRRR: held in the latch
        LD A,15
        SUB C
        OUT (VDPDATA),A         ; odd byte %----BBBB: the colour is stored
        INC C
        BIT 4,C
        JR Z,.ramp

        LD HL,0
        CALL vram_write
        LD D,1
        CALL load_font
        LD HL,SOLID*32          ; tiles 64-79: one per colour
        CALL vram_write
        LD C,0
.solid: LD B,8
.srow:  LD A,C
        LD D,4
.plane: RRCA
        LD E,A
        SBC A,A
        OUT (VDPDATA),A
        LD A,E
        DEC D
        JR NZ,.plane
        DJNZ .srow
        INC C
        BIT 4,C
        JR Z,.solid

        ; the window's edge: rows 3 and 20, columns 6 and 25
        LD HL,NAMES + (3*32+6)*2
        LD B,20
        CALL frame_row
        LD HL,NAMES + (20*32+6)*2
        LD B,20
        CALL frame_row
        LD HL,NAMES + (4*32+6)*2
        LD B,16
.sides: PUSH BC
        PUSH HL
        LD B,1
        CALL frame_row
        POP HL
        PUSH HL
        LD DE,19*2
        ADD HL,DE
        LD B,1
        CALL frame_row
        POP HL
        LD DE,32*2
        ADD HL,DE
        POP BC
        DJNZ .sides

        LD HL,NAMES + (11*32+8)*2 ; two rows of the gradient, colours 16-31
        CALL gradient_row
        LD HL,NAMES + (12*32+8)*2
        CALL gradient_row

        LD HL,texts
        CALL print_texts

        XOR A
        LD (note),A
        LD (level),A
        INC A
        LD (wait),A
        LD A,$FF
        LD (pan),A
        LD (start),A

        IN A,(VDPCTRL)          ; clear the frame interrupt flagged while the display was off
        LD A,$E0                ; display and frame interrupt on
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI

loop:   HALT
        CALL draw               ; VRAM in the vertical blank
        IN A,(START_PORT)
        LD (start),A
        CALL music
        JR loop

; HL = name table address, B = count: frame tiles.
frame_row:
        CALL vram_write
.loop:  LD A,FRAME
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        DJNZ .loop
        RET

; HL = name table address: tiles of colours 0-15 from the second palette.
gradient_row:
        CALL vram_write
        LD B,SOLID
.loop:  LD A,B
        OUT (VDPDATA),A
        LD A,GRADIENT>>8
        OUT (VDPDATA),A
        INC B
        LD A,B
        CP SOLID+16
        JR NZ,.loop
        RET

; ---------------------------------------------------------------- the sound

music:
        LD HL,wait
        DEC (HL)
        JR NZ,.fade
        LD (HL),TEMPO
        LD A,(note)             ; the next note and where it goes
        LD E,A
        INC A
        AND 7
        LD (note),A
        LD D,0
        LD HL,pans
        ADD HL,DE
        LD A,(HL)
        LD (pan),A
        OUT (STEREO),A
        LD HL,tones
        ADD HL,DE
        ADD HL,DE
        LD E,(HL)
        INC HL
        LD D,(HL)               ; DE = the 10-bit tone value
        LD A,E
        AND $0F
        OR $80                  ; tone 0's latch
        OUT (PSG),A
        LD A,E
        LD B,4
.shift: SRL D
        RRA
        DJNZ .shift
        AND $3F
        OUT (PSG),A
        LD A,60
        LD (level),A

.fade:  LD A,(level)            ; level -= 3, not below 0
        SUB 3
        JR NC,.keep
        XOR A
.keep:  LD (level),A
        RRCA
        RRCA
        AND $0F
        XOR $0F
        OR $90                  ; tone 0's volume latch
        OUT (PSG),A
        RET

; port $06 for each note: tone 0 (bits 4 and 0) left, both, right, both
pans:   .db $10, $11, $01, $11, $10, $11, $01, $11

; tone values: 3579545 / (32 x frequency)
tones:  .dw 428, 339, 285, 214, 254, 339, 428, 285 ; C4 E4 G4 C5 A4 E4 C4 G4

; ---------------------------------------------------------------- the lamps

draw:
        LD A,(pan)
        LD C,A
        LD HL,NAMES + (16*32+10)*2 ; left: lit while tone 0 goes there
        BIT 4,C
        CALL lamp
        LD HL,NAMES + (16*32+19)*2 ; right
        BIT 0,C
        CALL lamp
        LD A,(start)
        CPL                     ; 1 = pressed
        LD HL,NAMES + (18*32+16)*2
        BIT 7,A
                                ; fall through
; HL = name table address, Z = off: 3 lamp tiles.
lamp:
        LD A,LAMP
        JR Z,.off
        INC A
.off:   CALL vram_write_a
        LD B,3
.loop:  OUT (VDPDATA),A
        LD E,A
        XOR A
        OUT (VDPDATA),A
        LD A,E
        DJNZ .loop
        RET

; vram_write keeping A
vram_write_a:
        PUSH AF
        CALL vram_write
        POP AF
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

; ---------------------------------------------------------------- data

palette:                        ; 2 bytes a colour: %GGGGRRRR, %----BBBB
        .db $10, $05            ; 0 navy
        .db $FF, $0F            ; 1 white
        .db $BF, $02            ; 2 gold: the frame
        .db $33, $03            ; 3 grey: a lamp off
        .db $F2, $04            ; 4 green: a lamp lit
        .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00

texts:
        .dw NAMES + (5*32+11)*2
        .asciiz "GAME GEAR"
        .dw NAMES + (7*32+8)*2
        .asciiz "160 X 144 WINDOW"
        .dw NAMES + (9*32+7)*2
        .asciiz "16 OF 4096 COLOURS"
        .dw NAMES + (14*32+10)*2
        .asciiz "STEREO PSG"
        .dw NAMES + (16*32+8)*2
        .asciiz "L"
        .dw NAMES + (16*32+23)*2
        .asciiz "R"
        .dw NAMES + (18*32+10)*2
        .asciiz "START"
        .dw NAMES + (1*32+4)*2
        .asciiz "OUTSIDE THE LCD'S WINDOW"
        .dw NAMES + (22*32+4)*2
        .asciiz "DRAWN BUT NEVER SHOWN"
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
