; The pads and the Reset button (crates/necro-vm/tests/sms_programs.rs, which sets them before
; the first tick: pad 1 Up and button 1, pad 2 Down, Right and button 2, Reset). The program
; records $DC and $DD and the test checks them against the model; $C000-$C001 hold $600D
; (little-endian: $0D, $60) once they are recorded, or the number of the first check that failed in
; $C000 with $00 in $C001.
;
;  $C002  $DC: pad 1 in bits 0-5, pad 2's Up and Down in bits 6-7, 0 = pressed
;  $C003  $DD: pad 2's Left, Right, 1 and 2 in bits 0-3, Reset in bit 4 (the first Master
;         System only), 1 in bit 5, the TH inputs in bits 6-7
;
;  1  pad 1 reads Up and button 1 on every model
;
;   necro -t sms -o pad.sms tests/vm/sms/pad.s

RESULT  = $C000                 ; 2 bytes
PORT_A  = $C002
PORT_B  = $C003

.org $0 $7FFF
.cartridge

        DI
        LD SP,$DFF0
        IN A,(JOY1)
        LD (PORT_A),A
        IN A,(JOY2)
        LD (PORT_B),A

        LD D,1                  ; check 1
        LD A,(PORT_A)
        AND %00111111
        CP %00101110
        JR NZ,fail

pass:   LD HL,$600D
        LD (RESULT),HL
.halt:  JR .halt

fail:   LD A,D
        LD (RESULT),A
        XOR A
        LD (RESULT+1),A
.halt:  JR .halt

.goto $66
        RETN
