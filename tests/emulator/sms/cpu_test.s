; Master System CPU test. The harness runs it in MAME's Sega Mark III driver (the Japanese
; Master System, which needs no BIOS) and checks RAM.
;
; PLATFORM sms
; DRIVER sg1000m3
; FRAMES 30
; EXPECT $C000 29 B1 15 9F 47 37 42 05 FB
;   $C000-01  CRC-16/CCITT-FALSE of "123456789" (= $29B1)
;   $C002-03  123 * 45 (= $159F)
;   $C004     $19 + $28 with DAA (= $47 BCD)
;   $C005     sum of 1..10 with ADD A,(IY+d) (= 55)
;   $C006     done marker, restored through EX AF,AF'
;   $C007     CPIR: BC left after finding 'R' in "NECRO" (1) + 4
;   $C008     NEG of 5
; EXPECT $C010 4E 45 43 52 4F
;   $C010     "NECRO" copied with LDIR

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
    LD IX,$C000

    ; --- CRC-16/CCITT-FALSE: DE = crc, B counts bytes (DJNZ)
    LD HL,data
    LD DE,$FFFF
    LD B,data_end-data
.next:
    LD A,(HL)
    INC HL
    CALL crc_byte
    DJNZ .next
    LD (IX+0),D
    LD (IX+1),E

    ; --- 123 * 45
    LD HL,0
    LD DE,123
    LD A,45
    LD B,8
.mul:
    ADD HL,HL
    SLA A
    JR NC,.noadd
    ADD HL,DE
.noadd:
    DJNZ .mul
    LD (IX+2),H
    LD (IX+3),L

    ; --- BCD
    LD A,$19
    ADD A,$28
    DAA
    LD (IX+4),A

    ; --- sum through IY
    LD IY,table
    XOR A
    LD B,10
.sum:
    ADD A,(IY+0)
    INC IY
    DJNZ .sum
    LD (IX+5),A

    ; --- LDIR copy
    LD HL,msg
    LD DE,$C010
    LD BC,msg_end-msg
    LDIR

    ; --- CPIR: find 'R' in the message; BC counts down from 5 and is 1 after the match
    LD HL,msg
    LD BC,msg_end-msg
    LD A,'R'
    CPIR
    LD A,C
    ADD A,4            ; 1 + 4 = 5
    LD (IX+7),A

    ; --- NEG
    LD A,5
    NEG
    LD (IX+8),A

    ; --- shadow registers
    LD A,$42
    EX AF,AF'
    LD A,0
    EXX
    EXX
    EX AF,AF'
    LD (IX+6),A
.forever:
    JR .forever

; A = byte, DE = crc (C counts bits; B belongs to the caller)
crc_byte:
    XOR D
    LD D,A
    LD C,8
.bit:
    SLA E
    RL D
    JR NC,.nox
    LD A,D
    XOR $10
    LD D,A
    LD A,E
    XOR $21
    LD E,A
.nox:
    DEC C
    JR NZ,.bit
    RET

data:
    .db "123456789"
data_end:

table:
    .db 1, 2, 3, 4, 5, 6, 7, 8, 9, 10

msg:
    .ascii "NECRO"
msg_end:
