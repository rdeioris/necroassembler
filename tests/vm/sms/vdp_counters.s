; The VDP's counters (crates/necro-vm/tests/sms_programs.rs, which checks what this records
; against the V and H counters' documented sequences). Nothing here fails: $C000-$C001 hold $600D
; (little-endian: $0D, $60) once everything is recorded.
;
;  $C100  313 bytes: the V counter at each change, from the change after it read $40, in 192 lines
;  $C300  the same in 224 lines (M2 and M1 set: 192 on the first Master System)
;  $C500  the same in 240 lines (M2 and M3 set: 192 on the first Master System)
;  $C700  16 pairs, H counter then V counter, 104 T-states (156 pixels) apart: TH rises (port $3F
;         $55 then $F5), latching the H counter, which is read, then the V counter is read; from
;         the line after the one the V counter reads $40 on, in 192 lines
;
;   necro -t sms -o vdp_counters.sms tests/vm/sms/vdp_counters.s

RESULT  = $C000                 ; 2 bytes
SEQ192  = $C100
SEQ224  = $C300
SEQ240  = $C500
SAMPLES = $C700
CHANGES = 313                   ; a PAL frame's lines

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
        LD HL,SEQ192
        CALL capture
        LD A,$06                ; mode 4, M2
        LD B,0
        CALL set_reg
        LD A,$90                ; M1: 224 lines
        LD B,1
        CALL set_reg
        LD HL,SEQ224
        CALL capture
        LD A,$88                ; M3: 240 lines
        LD B,1
        CALL set_reg
        LD HL,SEQ240
        CALL capture
        LD A,$04                ; 192 lines again
        LD B,0
        CALL set_reg
        LD A,$80
        LD B,1
        CALL set_reg

        CALL wait_40
        LD HL,SAMPLES
        LD B,16
        LD D,%01010101          ; both TH outputs low
        LD E,%11110101          ; both high
.h:     LD A,D
        OUT ($3F),A
        LD A,E
        OUT ($3F),A             ; TH rises: the H counter latched
        IN A,(HCOUNTER)
        LD (HL),A
        INC HL
        IN A,(VCOUNTER)
        LD (HL),A
        INC HL
        LD A,(RESULT)           ; 13 T-states: the loop is 104
        DJNZ .h
        LD A,$FF
        OUT ($3F),A

        LD HL,$600D
        LD (RESULT),HL
.halt:  JR .halt

; Waits for the V counter to read $40, then for it to change.
wait_40:
        IN A,(VCOUNTER)
        CP $40
        JR NZ,wait_40
.same:  IN A,(VCOUNTER)
        CP $40
        JR Z,.same
        RET

; Records at HL the V counter at each of its next CHANGES changes, from the line after the one
; it reads $40 on.
capture:
        CALL wait_40
        LD BC,CHANGES
        JR .new
.wait:  IN A,(VCOUNTER)
        CP E
        JR Z,.wait
.new:   LD E,A
        LD (HL),A
        INC HL
        DEC BC
        LD A,B
        OR C
        JR NZ,.wait
        RET

; VDP register B = A.
set_reg:
        OUT (VDPCTRL),A
        LD A,B
        OR CMD_REG
        OUT (VDPCTRL),A
        RET
