; The Pause button (crates/necro-vm/tests/sms_programs.rs presses it twice while the program
; runs, holding it for frames each time): the Z80 takes an NMI at $0066 once per press. The
; handler counts them at $C002; once there are two, $C000-$C001 hold $600D (little-endian: $0D,
; $60), or the number of the first check that failed in $C000 with $00 in $C001.
;
;  1  the NMI interrupted the main loop: its return address is inside it
;  2  no third NMI came: the count stays 2
;
;   necro -t sms -o pause.sms tests/vm/sms/pause.s

RESULT  = $C000                 ; 2 bytes
COUNT   = $C002                 ; the NMIs taken

.org $0 $7FFF
.cartridge

        DI
        LD SP,$DFF0
        JP main

.goto $66
        PUSH AF
        PUSH HL
        LD HL,COUNT
        INC (HL)
        LD HL,4                 ; the return address, under AF and HL
        ADD HL,SP
        LD A,(HL)
        INC HL
        LD H,(HL)
        LD L,A
        LD A,H                  ; the loop is in one 256-byte page
        CP loop >> 8
        JR NZ,.bad
        LD A,L
        CP loop & $FF
        JR C,.bad
        CP (done & $FF) + 1
        JR NC,.bad
        POP HL
        POP AF
        RETN
.bad:   LD D,1
        JP fail

main:
loop:   LD A,(COUNT)
        CP 2
done:   JR NZ,loop

        LD HL,$600D             ; two: passed, unless a third comes
        LD (RESULT),HL
        LD D,2                  ; check 2
.wait:  LD A,(COUNT)
        CP 2
        JR Z,.wait

fail:   LD A,D
        LD (RESULT),A
        XOR A
        LD (RESULT+1),A
.halt:  JR .halt
