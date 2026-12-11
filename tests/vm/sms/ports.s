; The I/O ports on every model and region (crates/necro-vm/tests/sms_programs.rs, which holds pad
; 1's Up from the start). The program records what it reads and the test checks it against the
; model and the region; $C000-$C001 hold $600D (little-endian: $0D, $60) once everything is
; recorded, or the number of the first check that failed in $C000 with $00 in $C001.
;
;  $C002  $DD & $C0 with both TH outputs high ($3F = $F5): $C0 export, $00 Japanese
;  $C003  $DD & $C0 with both TH outputs low ($3F = $55): $00
;  $C004  $DD with every pin an input again ($3F = $FF)
;  $C005  the nationalisation check: 1 a Japanese console, 0 export
;  $C006  in $3E: $FF (write only)
;  $C007  in $00: the Game Gear's Start, region and video; $FF on the Master System
;  $C008  $DC with the I/O chip disabled ($3E = $AF): $FF, but the Game Gear ignores $3E
;  $C009  $DC with it enabled again
;  $C00A  in $01-$06, six bytes: the Game Gear's serial registers and stereo; $FF on the
;         Master System
;
;  1  $DD's TH bits read high with TH an input
;  2  $DC reads pad 1's Up (and nothing else) with the I/O chip enabled
;
;   necro -t sms -o ports.sms tests/vm/sms/ports.s

RESULT  = $C000                 ; 2 bytes
TH_HIGH = $C002
TH_LOW  = $C003
INPUTS  = $C004
JAPAN   = $C005
IN_3E   = $C006
IN_00   = $C007
IO_OFF  = $C008
IO_ON   = $C009
GG_REGS = $C00A                 ; 6 bytes

.org $0 $7FFF
.cartridge

        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $66
        RETN

main:
        LD A,%11110101          ; both TH outputs, high; TR inputs
        OUT ($3F),A
        IN A,(JOY2)
        AND %11000000
        LD (TH_HIGH),A
        LD A,%01010101          ; both TH outputs, low
        OUT ($3F),A
        IN A,(JOY2)
        AND %11000000
        LD (TH_LOW),A
        LD A,%11111111          ; every pin an input
        OUT ($3F),A
        IN A,(JOY2)
        LD (INPUTS),A

        CALL japanese
        LD (JAPAN),A

        IN A,($3E)
        LD (IN_3E),A
        IN A,($00)
        LD (IN_00),A

        LD A,$AF                ; the I/O chip off, the cartridge and the RAM on
        OUT ($3E),A
        IN A,(JOY1)
        LD (IO_OFF),A
        LD A,$AB
        OUT ($3E),A
        IN A,(JOY1)
        LD (IO_ON),A

        LD HL,GG_REGS
        LD C,$01
        LD B,6
.regs:  IN A,(C)
        LD (HL),A
        INC HL
        INC C
        DJNZ .regs

        LD D,1                  ; check 1
        LD A,(INPUTS)
        AND %11000000
        CP %11000000
        JR NZ,fail
        INC D                   ; check 2
        LD A,(IO_ON)
        AND %00111111
        CP %00111110
        JR NZ,fail

pass:   LD HL,$600D
        LD (RESULT),HL
.halt:  JR .halt

fail:   LD A,D
        LD (RESULT),A
        XOR A
        LD (RESULT+1),A
.halt:  JR .halt

; A = 1 on a Japanese console, 0 on an export one: TH, driven high then low, reads back what was
; written only on an export console.
japanese:
        LD A,%11110101
        OUT ($3F),A
        IN A,(JOY2)
        AND %11000000
        CP %11000000
        JR NZ,.yes
        LD A,%01010101
        OUT ($3F),A
        IN A,(JOY2)
        AND %11000000
        JR NZ,.yes
        LD A,%11111111
        OUT ($3F),A
        XOR A
        RET
.yes:   LD A,%11111111
        OUT ($3F),A
        LD A,1
        RET
