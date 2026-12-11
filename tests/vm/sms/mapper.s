; The Sega mapper on a 512 KB cartridge (crates/necro-vm/tests/sms_programs.rs). Every 16 KB
; bank holds its number at $2000 into it; the program pages each bank through each slot and reads
; it back, then the cartridge RAM and the mirrors. All of the code is in the first 1 KB, which
; stays bank 0 whatever slot 0 holds. $C000-$C001 hold $600D (little-endian: $0D, $60), or the
; number of the first check that failed in $C000 with $00 in $C001.
;
;  1  slot 0 ($0400-$3FFF) shows each of the 32 banks
;  2  slot 1 ($4000-$7FFF) shows each bank
;  3  slot 2 ($8000-$BFFF) shows each bank
;  4  bank N + 32 is bank N (the ROM is 32 banks)
;  5  $FFFC bit 3 puts the cartridge RAM in slot 2, bit 2 picks its bank
;  6  $FFFC bit 4 puts the cartridge RAM's first 16 KB over $C000-$FFFF
;  7  the RAM is mirrored at $E000-$FFFF, and the mapper's registers read back from it
;  8  the ROM ignores writes, even with $FFFC bit 7 set
;
;   necro -t sms -o mapper.sms tests/vm/sms/mapper.s

RESULT  = $C000                 ; 2 bytes
MARKER  = $2000                 ; where a bank's number is, in the bank

.org $0 $7FFFF
.cartridge

        DI
        LD SP,$DFF0
        JP main

.goto $66
        RETN

main:
        LD HL,MAPPER_SLOT0      ; the slot's register
        LD IX,MARKER            ; where its banks' markers show
        LD E,0                  ; the slot
.slot:  LD A,E                  ; check 1 + the slot
        INC A
        LD D,A
        LD B,0                  ; the bank
.bank:  LD (HL),B
        LD A,(IX+0)
        CP B
        JP NZ,fail
        LD A,B                  ; the same bank, 32 on
        ADD A,32
        LD (HL),A
        LD A,(IX+0)
        CP B
        JR Z,.wrap
        LD D,4                  ; check 4
        JP fail
.wrap:  INC B
        LD A,B
        CP 32
        JR NZ,.bank
        LD (HL),E               ; back to the slot's own bank (0, 1, 2)
        INC HL
        LD BC,$4000
        ADD IX,BC
        INC E
        LD A,E
        CP 3
        JR NZ,.slot

        LD D,5                  ; check 5
        LD A,$08                ; the cartridge RAM's bank 0 in slot 2
        LD (MAPPER_CTRL),A
        LD A,$11
        LD ($8000),A
        LD A,$0C                ; its bank 1
        LD (MAPPER_CTRL),A
        LD A,$22
        LD ($8000),A
        LD A,$08
        LD (MAPPER_CTRL),A
        LD A,($8000)
        CP $11
        JP NZ,fail
        LD A,$0C
        LD (MAPPER_CTRL),A
        LD A,($8000)
        CP $22
        JP NZ,fail
        XOR A                   ; ROM in slot 2 again
        LD (MAPPER_CTRL),A
        LD A,($A000)
        CP 2
        JP NZ,fail

        LD D,6                  ; check 6: no stack while the console's RAM is away
        LD A,$10
        LD (MAPPER_CTRL),A      ; the cartridge RAM over $C000
        LD A,$33
        LD ($C100),A
        LD A,($C100)
        LD C,A                  ; what the cartridge RAM gave
        XOR A
        LD (MAPPER_CTRL),A      ; the console's RAM back
        LD A,C
        CP $33
        JP NZ,fail
        LD A,($C100)            ; the console's RAM wasn't written
        CP $33
        JP Z,fail
        LD A,$08                ; the same byte, in slot 2: bank 0 of the cartridge RAM
        LD (MAPPER_CTRL),A
        LD A,($8100)
        LD C,A
        XOR A
        LD (MAPPER_CTRL),A
        LD A,C
        CP $33
        JP NZ,fail

        LD D,7                  ; check 7
        LD A,$44
        LD ($C200),A
        LD A,($E200)
        CP $44
        JP NZ,fail
        LD A,$55
        LD ($FE00),A
        LD A,($DE00)
        CP $55
        JP NZ,fail
        LD A,($FFFF)            ; slot 2's register, as written
        CP 2
        JP NZ,fail
        LD A,($DFFE)            ; slot 1's, under the mirror
        CP 1
        JP NZ,fail

        LD D,8                  ; check 8
        LD A,$80
        LD (MAPPER_CTRL),A
        LD A,$99
        LD ($A000),A
        LD ($0100),A
        XOR A
        LD (MAPPER_CTRL),A
        LD A,($A000)
        CP 2
        JP NZ,fail
        LD A,($0100)
        CP $99
        JP Z,fail

pass:   LD HL,$600D
        LD (RESULT),HL
.halt:  JR .halt

fail:   LD A,D
        LD (RESULT),A
        XOR A
        LD (RESULT+1),A
.halt:  JR .halt

.goto $400                      ; the code ends in the fixed first 1 KB

; each bank's number
.goto $2000
        .db 0
.goto $6000
        .db 1
.goto $A000
        .db 2
.goto $E000
        .db 3
.goto $12000
        .db 4
.goto $16000
        .db 5
.goto $1A000
        .db 6
.goto $1E000
        .db 7
.goto $22000
        .db 8
.goto $26000
        .db 9
.goto $2A000
        .db 10
.goto $2E000
        .db 11
.goto $32000
        .db 12
.goto $36000
        .db 13
.goto $3A000
        .db 14
.goto $3E000
        .db 15
.goto $42000
        .db 16
.goto $46000
        .db 17
.goto $4A000
        .db 18
.goto $4E000
        .db 19
.goto $52000
        .db 20
.goto $56000
        .db 21
.goto $5A000
        .db 22
.goto $5E000
        .db 23
.goto $62000
        .db 24
.goto $66000
        .db 25
.goto $6A000
        .db 26
.goto $6E000
        .db 27
.goto $72000
        .db 28
.goto $76000
        .db 29
.goto $7A000
        .db 30
.goto $7E000
        .db 31
