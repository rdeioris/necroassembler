; The state a cartridge starts in (crates/necro-vm/tests/sms_programs.rs): what the stand-in BIOS
; (tests/emulator/support/sms_bios.s) leaves, as necro-vm's Sms::new starts. The registers are
; saved first, before anything changes them, then checked. $C000-$C001 hold $600D (little-endian:
; $0D, $60), or the number of the first check that failed in $C000 with $00 in $C001.
;
;  1  SP is $DFF0
;  2  AF is $AB44: A port $3E's value, F what the BIOS's XOR A left
;  3  BC, DE, HL, IX and IY are 0
;  4  interrupts are disabled: LD A,I copies IFF2 into P/V
;  5  RAM is cleared, from $C020 (past what this program saved) to $DFED
;  6  the BIOS's trampoline at $DFF0 (D3 3E C9), then 0 to $DFFB
;  7  the mapper's registers as written through RAM: 00 00 01 02 at $DFFC
;
;   necro -t sms -o start.sms tests/vm/sms/start.s

RESULT  = $C000                 ; 2 bytes
SAVED   = $C002                 ; the registers at entry, 2 bytes each:
S_SP    = SAVED                 ;   SP
S_AF    = SAVED+2               ;   AF
S_BC    = SAVED+4
S_DE    = SAVED+6
S_HL    = SAVED+8
S_IX    = SAVED+10
S_IY    = SAVED+12
S_IFF   = SAVED+14              ;   AF after LD A,I: P/V (bit 2 of F) is IFF2
CLEARED = $C020                 ; RAM from here should be 0 ...
STACK   = $DFEE                 ; ... up to here, where this program's pushes land

.org $0 $7FFF
.cartridge

        LD (S_SP),SP            ; nothing changes a register before these
        LD (S_HL),HL
        LD (S_BC),BC
        LD (S_DE),DE
        LD (S_IX),IX
        LD (S_IY),IY
        PUSH AF
        POP HL
        LD (S_AF),HL
        LD A,I
        PUSH AF
        POP HL
        LD (S_IFF),HL
        JP main

.goto $38
        RETI                    ; nothing enables interrupts

.goto $66
        RETN

main:
        LD SP,STACK+2           ; the stack where it started
        LD D,1                  ; check 1
        LD HL,(S_SP)
        LD BC,$DFF0
        CALL compare
        INC D                   ; check 2
        LD HL,(S_AF)
        LD BC,$AB44
        CALL compare
        INC D                   ; check 3
        LD HL,(S_BC)
        LD BC,0
        CALL compare
        LD HL,(S_DE)
        CALL compare
        LD HL,(S_HL)
        CALL compare
        LD HL,(S_IX)
        CALL compare
        LD HL,(S_IY)
        CALL compare

        INC D                   ; check 4
        LD A,(S_IFF)            ; F
        AND $04                 ; P/V
        JR NZ,fail

        INC D                   ; check 5
        LD HL,CLEARED
        LD BC,STACK-CLEARED
.clear: LD A,(HL)
        OR A
        JR NZ,fail
        INC HL
        DEC BC
        LD A,B
        OR C
        JR NZ,.clear

        INC D                   ; check 6
        LD HL,$DFF0
        LD DE,tail
        LD B,16
.tail:  LD A,(DE)
        CP (HL)
        JR NZ,.bad
        INC HL
        INC DE
        DJNZ .tail
        JR pass
.bad:   LD D,6                  ; DE held the table: say which half failed
        LD A,L
        CP $FC
        JR C,fail
        LD D,7                  ; check 7

fail:   LD A,D
        LD (RESULT),A
        XOR A
        LD (RESULT+1),A
.halt:  JR .halt

pass:   LD HL,$600D
        LD (RESULT),HL
.halt:  JR .halt

; Fails (check D) unless HL = BC.
compare:
        OR A
        SBC HL,BC
        RET Z
        POP HL                  ; drop the return address
        JR fail

; $DFF0-$DFFF as the BIOS leaves them.
tail:   .db $D3,$3E,$C9,0,0,0,0,0,0,0,0,0,$00,$00,$01,$02
