; The Game Gear (crates/necro-vm/tests/sms_programs.rs checks what this records, CRAM, and the
; frame buffer's pixels at the edges of the 160 x 144 window). $C000-$C001 hold $600D
; (little-endian: $0D, $60) once everything is recorded.
;
;  $C002  in $00: Start up, the region, NTSC
;  $C003  in $00 after writing $00 to it (writes are ignored)
;  $C004  in $01-$06 at the start: the serial registers' and the stereo's power-on values
;  $C00A  in $01-$06 after writing $11, $22, $33, $44, $55 and $5A to them
;
; CRAM: colour i = (i AND 15) x $100 + 17i (mod 256), each an even byte (latched) then an odd one
; (which writes both); then the latch: $56 to $22 (latched only), and $07 to $25 (an odd byte alone,
; which writes the latch's $56 at $24 with it: colour 18 = $0756, colour 17 untouched).
;
; The picture: mode 4, every name tile 1, whose pixel x is colour x + 1 on every row, so each
; column of the screen is told apart by its colour; the display on for a frame.
;
;   necro -t sms -o gg.sms tests/vm/sms/gg.s

RESULT  = $C000                 ; 2 bytes
IN_00   = $C002
IN_00W  = $C003
REGS0   = $C004                 ; 6 bytes
REGS1   = $C00A                 ; 6 bytes

.org $0 $7FFF
.cartridge

        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $38
        RETI

main:
        IN A,($00)
        LD (IN_00),A
        XOR A
        OUT ($00),A
        IN A,($00)
        LD (IN_00W),A

        LD HL,REGS0
        CALL read_regs
        LD HL,writes
        LD C,$01
        LD B,6
.w:     LD A,(HL)
        OUT (C),A
        INC HL
        INC C
        DJNZ .w
        LD HL,REGS1
        CALL read_regs

        LD HL,regs              ; mode 4, the display off
        LD B,regs_end - regs
        LD C,VDPCTRL
        OTIR

        LD HL,$C000             ; CRAM: 32 colours, low byte (latched) then high byte
        CALL ctrl
        LD B,32
        LD E,0                  ; colour i
        LD D,0                  ; 17i
.cram:  LD A,D
        OUT (VDPDATA),A
        LD A,E
        AND 15
        OUT (VDPDATA),A
        INC E
        LD A,D
        ADD A,17
        LD D,A
        DJNZ .cram

        LD HL,$C022             ; the latch: an even byte alone
        CALL ctrl
        LD A,$56
        OUT (VDPDATA),A
        LD HL,$C025             ; then an odd byte alone, at another colour
        CALL ctrl
        LD A,$07
        OUT (VDPDATA),A

        LD HL,$0020 | $4000     ; tile 1: pixel x colour x + 1
        CALL ctrl
        LD B,8
.tile:  LD A,$AA
        OUT (VDPDATA),A
        LD A,$66
        OUT (VDPDATA),A
        LD A,$1E
        OUT (VDPDATA),A
        LD A,$01
        OUT (VDPDATA),A
        DJNZ .tile

        LD HL,$3800 | $4000     ; the name table: tile 1 everywhere
        CALL ctrl
        LD BC,32 * 28
.names: LD A,1
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        DEC BC
        LD A,B
        OR C
        JR NZ,.names

        LD HL,$3F00 | $4000     ; no sprites
        CALL ctrl
        LD A,$D0
        OUT (VDPDATA),A

        LD A,$40                ; the display on
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A

.top:   IN A,(VCOUNTER)         ; a whole frame drawn: from its first lines ...
        CP $10
        JR NZ,.top
.c1:    IN A,(VCOUNTER)         ; ... to the line after the active display
        CP $C1
        JR NZ,.c1
        LD HL,$600D
        LD (RESULT),HL
.spin:  JR .spin

; Reads ports $01-$06 into HL's six bytes.
read_regs:
        LD C,$01
        LD B,6
.r:     IN A,(C)
        LD (HL),A
        INC HL
        INC C
        DJNZ .r
        RET

; Control port word HL: low byte first.
ctrl:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OUT (VDPCTRL),A
        RET

writes: .db $11,$22,$33,$44,$55,$5A

regs:
        .db $00,CMD_REG|1       ; the display off
        .db $04,CMD_REG|0       ; mode 4
        .db $FF,CMD_REG|2       ; names at $3800
        .db $FF,CMD_REG|5       ; SAT at $3F00
        .db $FB,CMD_REG|6
        .db $00,CMD_REG|7
        .db $00,CMD_REG|8
        .db $00,CMD_REG|9
regs_end:
