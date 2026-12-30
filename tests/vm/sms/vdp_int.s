; Where the VDP's interrupts are taken (crates/necro-vm/tests/sms_programs.rs, which checks what
; this records). The main program HALTs, so each interrupt is taken within a few T-states of being
; raised; the handler reads the V counter first, then latches the H counter (TH rises on port $3F)
; and reads it, then reads the status (which acknowledges). Each record is three bytes: V, H,
; status. Nothing here fails: $C000-$C001 hold $600D (little-endian: $0D, $60) once everything is
; recorded.
;
;  $C100  line interrupts with register 10 = 0: 4 records (lines 0, 1, 2, 3)
;  $C10C  register 10 = 1: 4 records (lines 1, 3, 5, 7)
;  $C118  register 10 = 5: 4 records (lines 5, 11, 17, 23)
;  $C124  register 10 = 95: 4 records (lines 95, 191, then the next frame's)
;  $C130  register 10 = 192: 2 records (line 192, the line after the active display, each frame)
;  $C136  the frame interrupt in 192 lines: 2 records
;  $C13C  the frame interrupt in 224 lines (192 on the first Master System): 1 record
;
; Each run of line interrupts starts in the vertical blanking (V counter $D0), where the line
; counter is reloaded from register 10 every line, after a status read clears what was pending.
;
;   necro -t sms -o vdp_int.sms tests/vm/sms/vdp_int.s

RESULT  = $C000                 ; 2 bytes
LEFT    = $C002                 ; records the handler has still to make
RECORDS = $C100

.org $0 $7FFF
.cartridge

        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $38
        JP handler

.goto $66
        RETN

main:
        LD HL,RECORDS
        LD D,0
        LD E,4
        CALL line_ints
        LD D,1
        CALL line_ints
        LD D,5
        CALL line_ints
        LD D,95
        CALL line_ints
        LD D,192
        LD E,2
        CALL line_ints

        LD E,2                  ; the frame interrupt, 192 lines
        LD A,$A0
        CALL frame_ints
        LD A,$06                ; 224 lines: M2 ...
        LD B,0
        CALL set_reg
        LD E,1
        LD A,$B0                ; ... and M1
        CALL frame_ints

        LD A,$FF
        OUT ($3F),A
        LD HL,$600D
        LD (RESULT),HL
.halt:  JR .halt

; E records of the line interrupt with register 10 = D, at HL.
line_ints:
        LD A,D
        LD B,10
        CALL set_reg
        CALL vblank
        IN A,(VDPCTRL)          ; nothing pending
        LD A,$14                ; mode 4, the line interrupt on
        LD B,0
        CALL set_reg
        CALL take
        LD A,$04                ; the line interrupt off
        LD B,0
        JP set_reg

; E records of the frame interrupt, with register 1 = A (the frame interrupt on), at HL.
frame_ints:
        PUSH AF
        CALL vblank
        IN A,(VDPCTRL)
        POP AF
        LD B,1
        CALL set_reg
        CALL take
        LD A,$80                ; the frame interrupt off
        LD B,1
        JP set_reg

; Takes interrupts until the handler has made E records.
take:
        LD A,E
        LD (LEFT),A
        EI
.wait:  HALT
        LD A,(LEFT)
        OR A
        JR NZ,.wait
        RET                     ; the last handler left interrupts disabled

; Waits for the V counter to read $D0.
vblank:
        IN A,(VCOUNTER)
        CP $D0
        JR NZ,vblank
        RET

; VDP register B = A.
set_reg:
        OUT (VDPCTRL),A
        LD A,B
        OR CMD_REG
        OUT (VDPCTRL),A
        RET

; Records V, H and the status at HL; enables interrupts again unless that was the last record.
handler:
        EX AF,AF'
        IN A,(VCOUNTER)
        LD (HL),A
        INC HL
        LD A,%01010101          ; both TH outputs low ...
        OUT ($3F),A
        LD A,%11110101          ; ... then high: the H counter latched
        OUT ($3F),A
        IN A,(HCOUNTER)
        LD (HL),A
        INC HL
        IN A,(VDPCTRL)
        LD (HL),A
        INC HL
        LD A,(LEFT)
        DEC A
        LD (LEFT),A
        JR Z,.last
        EX AF,AF'
        EI
        RETI
.last:  EX AF,AF'
        RETI
