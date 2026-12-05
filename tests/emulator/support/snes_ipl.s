; A stand-in for the SPC700 boot ROM, the 64 bytes at $FFC0 of the Super Nintendo's sound RAM,
; written for necroassembler (necro -t spc700). It speaks the same upload protocol as the
; original, so programs that load their sound code through it run unchanged:
;
;  1. it shows $AA and $BB on ports 0 and 1;
;  2. the main CPU puts an address on ports 2-3, something not zero on port 1 and $CC on port 0;
;     the value on port 0 comes back as the answer;
;  3. byte n of the block arrives on port 1 with n (mod 256) on port 0, and n comes back;
;  4. at the end the main CPU puts the next address on ports 2-3 and on port 0 a value one or more
;     above the next index: with port 1 not zero another block follows (step 3), with port 1 = 0
;     the code at that address starts.
;
; Pointer at $00-$01: the destination.

        .org $FFC0
reset:  mov x, #$EF
        mov sp, x
        mov $F4, #$AA
        mov $F5, #$BB
wait:   cmp $F4, #$CC
        bne wait
block:  movw ya, $F6            ; the address
        movw $00, ya
        mov y, $F4              ; answer with the command
        mov $F4, y
        mov a, $F5
        beq run
        mov y, #0
next:   cmp y, $F4              ; port 0 = the index: a byte; just above it: a new command
        beq byte
        bpl next
        bra block
byte:   mov a, $F5
        mov [$00]+y, a
        mov $F4, y
        inc y
        bne next
        inc $01
        bra next
run:    mov x, #0
        jmp [!$0000+x]

        .goto $FFFE
        .dw reset
