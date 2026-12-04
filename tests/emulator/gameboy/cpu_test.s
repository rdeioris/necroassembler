; Game Boy CPU test. The harness runs it in MAME (with tests/emulator/support/dmg_boot.s as
; the boot ROM) and checks work RAM.
;
; PLATFORM gameboy
; DRIVER gameboy
; FRAMES 60
; EXPECT $C000 29 B1 15 9F 47 37 42 AA
;   $C000-01  CRC-16/CCITT-FALSE of "123456789" (= $29B1)
;   $C002-03  123 * 45 (= $159F) with ADD HL,HL / ADD HL,DE
;   $C004     $19 + $28 with DAA (= $47 BCD)
;   $C005     sum of 1..10 with LD A,(HL+) (= 55)
;   $C006     done marker
;   $C007     value read back through LDH from high RAM
; EXPECT $C010 4E 45 43 52 4F
;   $C010     "NECRO" copied with LD (HL+),A / LD A,(DE)

.org $0 $7FFF
.goto $100
.cartridge
.cartridge_title "NECROTEST"

main:
    DI
    LD SP,$DFFF

    ; --- CRC-16/CCITT-FALSE: DE = crc
    LD DE,$FFFF
    LD HL,data
    LD B,data_end-data
.next:
    LD A,(HL+)
    CALL crc_byte
    DEC B
    JR NZ,.next
    LD A,D
    LD ($C000),A
    LD A,E
    LD ($C001),A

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
    DEC B
    JR NZ,.mul
    LD A,H
    LD ($C002),A
    LD A,L
    LD ($C003),A

    ; --- BCD
    LD A,$19
    ADD A,$28
    DAA
    LD ($C004),A

    ; --- sum of a table
    LD HL,table
    LD B,10
    XOR A
.sum:
    LD C,(HL)
    INC HL
    ADD A,C
    DEC B
    JR NZ,.sum
    LD ($C005),A

    ; --- string copy
    LD DE,msg
    LD HL,$C010
    LD B,msg_end-msg
.copy:
    LD A,(DE)
    INC DE
    LD (HL+),A
    DEC B
    JR NZ,.copy

    ; --- high RAM through LDH
    LD A,$AA
    LDH ($FF80),A
    XOR A
    LDH A,($80)
    LD ($C007),A

    LD A,$42
    LD ($C006),A
.forever:
    JR .forever

; A = byte, DE = crc (C is the bit counter; B belongs to the caller)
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
