; The TMS9918 modes (crates/necro-vm/tests/sms_programs.rs hashes the frame buffer's active display
; of each mode's last frame; Task 26 compares MAME's picture). With the display off it loads:
;
;  - patterns $0000-$17FF: byte k = 37k + (k's high byte) (mod 256), so Graphic II's thirds differ;
;  - colours $2000-$37FF: byte k = $1F + $53k + (k's high byte);
;  - names $3800-$3BBF (960: Text's 40 x 24 too): byte k = 7k + (k's high byte);
;  - sprite patterns $1800-$187F: byte k = $3C + $11k;
;  - the sprites (SAT at $3F00): five on lines 60-75 (a fifth sprite on line 60, number 4), the
;    second with the early clock bit, over the first (a collision), one at (200, 100), then $D0;
;  - CRAM: byte k = 13k (64 bytes: the Game Gear's 32 colours, the Master System's 32 twice);
;  - register 2 $0E (names $3800), 5 $7E (SAT $3F00), 6 $03 (sprite patterns $1800), 7 $F4.
;
; Then, from the line after the active display (V counter $C1), each mode for three frames: its
; number goes in $C002 as it is set, and the status read at the end of each frame in $C010 + the
; number (the last frame's stays):
;
;  1  Graphic I, 8x8 sprites (colours $2000)
;  2  Text (white on dark blue)
;  3  Graphic II, 16x16 sprites
;  4  Multicolor, 8x8 sprites magnified
;  5  Graphic II, registers 3 and 4 masking (3 = $9F, 4 = $00), 16x16 sprites magnified
;  6  the invalid text mode (M4 and M1): Text in CRAM's colours
;  7  Graphic I with register 0's early clock (sprites 8 further left), magnified
;
; and $C000-$C001 hold $600D (little-endian: $0D, $60) when the last has had its three frames.
;
;   necro -t sms -o vdp_legacy.sms tests/vm/sms/vdp_legacy.s

RESULT  = $C000                 ; 2 bytes
MODE    = $C002
FRAMES  = $C003
STATUSES = $C010                ; 8 bytes

.org $0 $7FFF
.cartridge

        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $38
        RETI

.goto $66
        RETN

main:
        LD HL,setup
        LD B,setup_end - setup
        LD C,VDPCTRL
        OTIR

        LD HL,$0000 | $4000     ; patterns
        LD BC,$1800
        LD DE,$0025
        CALL fill
        LD HL,$2000 | $4000     ; colours
        LD BC,$1800
        LD DE,$1F53
        CALL fill
        LD HL,$3800 | $4000     ; names
        LD BC,960
        LD DE,$0007
        CALL fill
        LD HL,$1800 | $4000     ; sprite patterns
        LD BC,128
        LD DE,$3C11
        CALL fill

        LD HL,$3F00 | $4000     ; the sprites
        CALL ctrl
        LD HL,sat
        LD B,sat_end - sat
        LD C,VDPDATA
        OTIR

        LD HL,$C000             ; CRAM
        CALL ctrl
        LD B,64
        XOR A
.cram:  OUT (VDPDATA),A
        ADD A,13
        DJNZ .cram

        XOR A
        LD (MODE),A
        INC A
        LD (FRAMES),A
        LD HL,modes
.frame: CALL wait_c1
        IN A,(VDPCTRL)          ; the frame's status, kept for the mode
        LD B,A
        LD A,(MODE)
        ADD A,STATUSES & $FF
        LD E,A
        LD D,STATUSES >> 8
        LD A,B
        LD (DE),A
        LD A,(FRAMES)
        DEC A
        LD (FRAMES),A
        JR NZ,.frame
        LD A,3
        LD (FRAMES),A
        LD A,(HL)
        CP $FF
        JR Z,.done
        LD B,8                  ; the next mode's registers 0, 1, 3 and 4
        LD C,VDPCTRL
        OTIR
        LD A,(MODE)
        INC A
        LD (MODE),A
        JR .frame

.done:  LD HL,$600D
        LD (RESULT),HL
.spin:  JR .spin

; Waits for the V counter to come to $C1.
wait_c1:
.off:   IN A,(VCOUNTER)
        CP $C1
        JR Z,.off
.on:    IN A,(VCOUNTER)
        CP $C1
        JR NZ,.on
        RET

; Fills VRAM from control word HL with BC bytes: byte k = D + k x E + (BC's high byte as it
; counts down).
fill:
        CALL ctrl
.loop:  LD A,D
        ADD A,B
        OUT (VDPDATA),A
        LD A,D
        ADD A,E
        LD D,A
        DEC BC
        LD A,B
        OR C
        JR NZ,.loop
        RET

; Control port word HL: low byte first.
ctrl:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OUT (VDPCTRL),A
        RET

setup:
        .db $00,CMD_REG|1       ; the display off
        .db $00,CMD_REG|0
        .db $0E,CMD_REG|2       ; names at $3800
        .db $7E,CMD_REG|5       ; SAT at $3F00
        .db $03,CMD_REG|6       ; sprite patterns at $1800
        .db $F4,CMD_REG|7       ; white text on a dark blue backdrop
        .db $00,CMD_REG|8
        .db $00,CMD_REG|9
setup_end:

sat:    .db 59,10,0,$02
        .db 59,40,4,$83         ; the early clock: 32 left, over the first
        .db 59,70,8,$04
        .db 59,100,12,$05
        .db 59,130,1,$06        ; the fifth on lines 60-67
        .db 99,200,5,$0F
        .db $D0,0,0,0
sat_end:

; Registers 0, 1, 3 and 4 for each mode, value then CMD_REG | n; $FF ends them.
modes:
        .db $00,CMD_REG|0, $40,CMD_REG|1, $80,CMD_REG|3, $00,CMD_REG|4   ; 1 Graphic I
        .db $00,CMD_REG|0, $50,CMD_REG|1, $80,CMD_REG|3, $00,CMD_REG|4   ; 2 Text
        .db $02,CMD_REG|0, $42,CMD_REG|1, $FF,CMD_REG|3, $03,CMD_REG|4   ; 3 Graphic II
        .db $00,CMD_REG|0, $49,CMD_REG|1, $80,CMD_REG|3, $00,CMD_REG|4   ; 4 Multicolor
        .db $02,CMD_REG|0, $43,CMD_REG|1, $9F,CMD_REG|3, $00,CMD_REG|4   ; 5 Graphic II, masked
        .db $04,CMD_REG|0, $50,CMD_REG|1, $80,CMD_REG|3, $00,CMD_REG|4   ; 6 invalid text mode
        .db $08,CMD_REG|0, $41,CMD_REG|1, $80,CMD_REG|3, $00,CMD_REG|4   ; 7 Graphic I, early clock
        .db $FF
