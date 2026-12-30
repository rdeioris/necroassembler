; Which VRAM writes land when they come close together (crates/necro-vm/tests/sms_programs.rs,
; which checks what this records). Pairs of data port writes, $A5 then $5A, are made at spacings of
; 11, 12 and 15-32 T-states (an I/O write comes in an OUT's last 4 T-states, at its 8th in
; OUT (n),A and its 9th in OUT (C),r, so 13 and 14 can't be made), each at 8 places in a line
; (13 T-states apart), first at the start of lines of the active display with the display on, then
; in the bottom border. Each pair writes its own two bytes from $2000 up; once all are made the display
; is turned off and the 640 bytes are read back to $C100: each pair's first byte always lands, its
; second ($5A) only if it wasn't lost. $C000-$C001 hold $600D (little-endian: $0D, $60) once
; everything is recorded.
;
;  $C100  the active display: 20 spacings (11, 12, 15, 16, ... 32) x 8 places x 2 bytes
;  $C240  the bottom border: the same
;
;   necro -t sms -o vdp_access.sms tests/vm/sms/vdp_access.s

RESULT  = $C000                 ; 2 bytes
ADDR    = $C002                 ; 2 bytes: the next pair's VRAM address
PHASE   = $C004                 ; the place in the line, 0-7
COUNT   = $C005                 ; spacings left
WAIT    = $C006                 ; 2 bytes: the routine waiting for a line
READ    = $C100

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
        LD A,$C0                ; the display on, no interrupts
        LD B,1
        CALL set_reg
        LD HL,$2000
        LD (ADDR),HL
        LD HL,next_active
        LD (WAIT),HL
        CALL spacings
        LD HL,next_border
        LD (WAIT),HL
        CALL spacings

        LD A,$80                ; the display off: read back
        LD B,1
        CALL set_reg
        LD HL,$2000
        CALL vram_read
        LD HL,READ
        LD BC,640
.back:  IN A,(VDPDATA)
        LD (HL),A
        INC HL
        DEC BC
        LD A,B
        OR C
        JR NZ,.back

        LD HL,$600D
        LD (RESULT),HL
.halt:  JR .halt

; Every spacing at every place, the lines waited for by (WAIT).
spacings:
        LD IX,blocks
        LD A,20
        LD (COUNT),A
.block: XOR A
        LD (PHASE),A
.place: CALL pair
        LD A,(PHASE)
        INC A
        LD (PHASE),A
        CP 8
        JR NZ,.place
        INC IX
        INC IX
        LD A,(COUNT)
        DEC A
        LD (COUNT),A
        JR NZ,.block
        RET

; One pair: at the start of a line, 13 x PHASE T-states later, the block at (IX).
pair:
        LD HL,(WAIT)
        CALL jp_hl
        LD HL,(ADDR)
        CALL vram_write
        INC HL
        INC HL
        LD (ADDR),HL
        LD A,(PHASE)
        INC A
        LD B,A
.delay: DJNZ .delay
        LD D,$A5
        LD A,$5A
        LD C,VDPDATA
        LD L,(IX+0)
        LD H,(IX+1)
jp_hl:  JP (HL)                 ; the block returns from the pair

; Waits for the next line whose V counter is $10-$AF (the active display).
next_active:
        IN A,(VCOUNTER)
        LD E,A
.same:  IN A,(VCOUNTER)
        CP E
        JR Z,.same
        CP $10
        JR C,next_active
        CP $B0
        JR NC,next_active
        RET

; Waits for a line whose V counter is $C2-$D4 (the bottom border, in 192 lines); where the pair
; falls in the line doesn't matter there, so pairs follow each other without waiting for a line.
next_border:
        IN A,(VCOUNTER)
        CP $C2
        JR C,next_border
        CP $D5
        JR NC,next_border
        RET

; The pairs: OUT (C),D, a delay, then OUT (VDPDATA),A (writing 11 T-states after its start ends
; the delay) or OUT (C),A (12); the delay from NOP (4), INC HL (6) and LD E,0 (7).
blocks:
        .dw s11,s12,s15,s16,s17,s18,s19,s20,s21,s22
        .dw s23,s24,s25,s26,s27,s28,s29,s30,s31,s32

s11:    OUT (C),D
        OUT (VDPDATA),A
        RET
s12:    OUT (C),D
        OUT (C),A
        RET
s15:    OUT (C),D
        NOP
        OUT (VDPDATA),A
        RET
s16:    OUT (C),D
        NOP
        OUT (C),A
        RET
s17:    OUT (C),D
        INC HL
        OUT (VDPDATA),A
        RET
s18:    OUT (C),D
        LD E,0
        OUT (VDPDATA),A
        RET
s19:    OUT (C),D
        NOP
        NOP
        OUT (VDPDATA),A
        RET
s20:    OUT (C),D
        NOP
        NOP
        OUT (C),A
        RET
s21:    OUT (C),D
        INC HL
        NOP
        OUT (VDPDATA),A
        RET
s22:    OUT (C),D
        LD E,0
        NOP
        OUT (VDPDATA),A
        RET
s23:    OUT (C),D
        INC HL
        INC HL
        OUT (VDPDATA),A
        RET
s24:    OUT (C),D
        LD E,0
        INC HL
        OUT (VDPDATA),A
        RET
s25:    OUT (C),D
        LD E,0
        LD E,0
        OUT (VDPDATA),A
        RET
s26:    OUT (C),D
        NOP
        NOP
        LD E,0
        OUT (VDPDATA),A
        RET
s27:    OUT (C),D
        NOP
        NOP
        NOP
        NOP
        OUT (VDPDATA),A
        RET
s28:    OUT (C),D
        NOP
        INC HL
        LD E,0
        OUT (VDPDATA),A
        RET
s29:    OUT (C),D
        INC HL
        INC HL
        INC HL
        OUT (VDPDATA),A
        RET
s30:    OUT (C),D
        NOP
        NOP
        NOP
        LD E,0
        OUT (VDPDATA),A
        RET
s31:    OUT (C),D
        NOP
        NOP
        NOP
        NOP
        NOP
        OUT (VDPDATA),A
        RET
s32:    OUT (C),D
        LD E,0
        LD E,0
        LD E,0
        OUT (VDPDATA),A
        RET

; VDP register B = A.
set_reg:
        OUT (VDPCTRL),A
        LD A,B
        OR CMD_REG
        OUT (VDPCTRL),A
        RET

; The VDP's address = HL, for writing VRAM.
vram_write:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OR CMD_VRAM
        OUT (VDPCTRL),A
        RET

; The VDP's address = HL, for reading VRAM (code 0).
vram_read:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OUT (VDPCTRL),A
        RET
