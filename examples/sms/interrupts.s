; Interrupts: a frame counter and a clock run by the frame interrupt, and a colour split that moves
; up and down, made by the line interrupt. Both come from the VDP and call $0038 (interrupt mode
; 1); the handler reads the VDP status to acknowledge them and to tell them apart. The main
; program does nothing at all: everything on screen is done by the two interrupts.
;
;   necro -t sms -o interrupts.sms examples/sms/interrupts.s

NAMES   = $3800
SAT     = $3F00
TOP     = $10                   ; colour 0 above the split: dark blue (%00BBGGRR)
BOTTOM  = $01                   ; and below it: dark red

; RAM
ticks   = $C000                 ; frames, 0-255, for the split's movement
sixty   = $C001                 ; frames into the current second
frames  = $C002                 ; frames, 4 BCD digits (big-endian: $C002 = thousands, hundreds)
seconds = $C004                 ; seconds, 4 BCD digits
split   = $C006                 ; the line the colour changes after

.org $0 $7FFF
.cartridge

; ---------------------------------------------------------------- vectors
        DI
        IM 1
        LD SP,$DFF0
        JP main

; The VDP raises its interrupt line for two reasons: the frame interrupt (the active display
; has ended, if register 1 bit 5 is set) and the line interrupt (the line counter, reloaded from
; register 10, has run out, if register 0 bit 4 is set). Reading the status port clears both
; and tells which: bit 7 is the frame interrupt; with bit 7 clear, it was a line.
.goto $38
irq:    PUSH AF
        IN A,(VDPCTRL)          ; status: acknowledges the interrupt
        RLA                     ; bit 7 into the carry
        JP C,frame_irq

        ; line interrupt: the counter ran out at the end of line [split]. Change colour 0
        ; for the lines below. This must be quick: a line lasts only 228 CPU cycles.
        XOR A
        OUT (VDPCTRL),A         ; CRAM address 0...
        LD A,CMD_CRAM
        OUT (VDPCTRL),A
        LD A,BOTTOM
        OUT (VDPDATA),A         ; ...gets the bottom colour
        POP AF
        EI
        RETI

.goto $66
        RETN

; The frame interrupt: the vertical blank has begun (line 192), ~70 lines without drawing,
; when VRAM can be written at any speed.
frame_irq:
        PUSH BC
        PUSH DE
        PUSH HL

        XOR A                   ; colour 0 back to the top colour for the next frame
        OUT (VDPCTRL),A
        LD A,CMD_CRAM
        OUT (VDPCTRL),A
        LD A,TOP
        OUT (VDPDATA),A

        ; move the split: 100 + 60 sin, so lines 40-160. Register 10 is reloaded into the
        ; line counter during the vertical blank, so the new value counts from the next frame
        LD HL,ticks
        INC (HL)
        LD A,(HL)
        AND 63
        LD E,A
        LD D,0
        LD HL,sine
        ADD HL,DE
        LD A,(HL)
        ADD A,100
        LD (split),A
        OUT (VDPCTRL),A
        LD A,CMD_REG|10
        OUT (VDPCTRL),A

        ; count: frames (BCD), and seconds every 60 frames
        LD HL,frames+1
        CALL bcd_inc
        LD HL,sixty
        INC (HL)
        LD A,(HL)
        CP 60
        JR NZ,.show
        LD (HL),0
        LD HL,seconds+1
        CALL bcd_inc

.show:  LD HL,NAMES + (7*32+18)*2
        CALL vram_write
        LD A,(frames)
        CALL two_digits
        LD A,(frames+1)
        CALL two_digits
        LD HL,NAMES + (8*32+18)*2
        CALL vram_write
        LD A,(seconds)
        CALL two_digits
        LD A,(seconds+1)
        CALL two_digits

        LD HL,NAMES + (12*32+24)*2 ; the split line in decimal
        CALL vram_write
        LD A,(split)
        LD B,'0'-32-1           ; hundreds: subtract 100 until it goes negative
.hund:  INC B
        SUB 100
        JR NC,.hund
        ADD A,100
        LD C,A
        LD A,B
        CALL entry
        LD A,C
        LD B,'0'-32-1           ; tens
.tens:  INC B
        SUB 10
        JR NC,.tens
        ADD A,10
        LD C,A
        LD A,B
        CALL entry
        LD A,C
        ADD A,'0'-32            ; units
        CALL entry

        POP HL
        POP DE
        POP BC
        POP AF
        EI                      ; interrupts come back on after the next instruction:
        RETI                    ; the return, so the stack never grows

; HL = the low byte of a big-endian pair of BCD bytes: adds 1
bcd_inc:
        LD A,(HL)
        ADD A,1
        DAA                     ; decimal adjust: $09 + 1 = $10, $99 + 1 = $00 and a carry
        LD (HL),A
        DEC HL
        LD A,(HL)
        ADC A,0
        DAA
        LD (HL),A
        RET

; A = two BCD digits: two name table entries
two_digits:
        PUSH AF
        RRCA
        RRCA
        RRCA
        RRCA
        AND $0F
        ADD A,'0'-32
        CALL entry
        POP AF
        AND $0F
        ADD A,'0'-32
entry:  OUT (VDPDATA),A         ; A = tile
        XOR A
        OUT (VDPDATA),A
        RET

; ---------------------------------------------------------------- main
main:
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
        LD HL,texts
        CALL print_texts

        LD HL,ticks             ; counters at 0
        LD B,7
.zero:  LD (HL),0
        INC HL
        DJNZ .zero

        IN A,(VDPCTRL)          ; clear the interrupts flagged while they were off: with
                                ; one pending, it would come at once, mid-picture
        ; both interrupts on: register 0 bit 4 (line), register 1 bit 5 (frame)
        LD A,$14
        OUT (VDPCTRL),A
        LD A,CMD_REG|0
        OUT (VDPCTRL),A
        LD A,$E0
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI

loop:   HALT                    ; nothing to do: sleep until the next interrupt
        JR loop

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
        .db 100,CMD_REG|10      ; line counter: an interrupt every 101 lines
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

palette:
        .db TOP, $3F, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00

sine:   ; 64 steps, +-60
        .db 0, 6, 12, 17, 23, 28, 33, 38, 42, 46, 50, 53, 55, 57, 59, 60
        .db 60, 60, 59, 57, 55, 53, 50, 46, 42, 38, 33, 28, 23, 17, 12, 6
        .db 0, -6, -12, -17, -23, -28, -33, -38, -42, -46, -50, -53, -55, -57, -59, -60
        .db -60, -60, -59, -57, -55, -53, -50, -46, -42, -38, -33, -28, -23, -17, -12, -6

texts:
        .dw NAMES + (2*32+11)*2
        .asciiz "INTERRUPTS"
        .dw NAMES + (5*32+4)*2
        .asciiz "FRAME INTERRUPT (VBLANK)"
        .dw NAMES + (7*32+10)*2
        .asciiz "FRAMES  0000"
        .dw NAMES + (8*32+10)*2
        .asciiz "SECONDS 0000"
        .dw NAMES + (12*32+3)*2
        .asciiz "LINE INTERRUPT AFTER 000"
        .dw NAMES + (14*32+3)*2
        .asciiz "COLOUR 0 TURNS RED BELOW"
        .dw NAMES + (20*32+6)*2
        .asciiz "THE MAIN LOOP IS EMPTY"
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
