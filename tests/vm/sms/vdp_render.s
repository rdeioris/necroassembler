; A mode 4 scene for the renderer (crates/necro-vm/tests/sms_programs.rs hashes the active display
; of the frame buffer; Task 26 compares MAME's picture). With the display off it loads:
;
;  - CRAM: colour i = (i x 11) AND $3F, the backdrop register 7's colour 3 of the sprite palette;
;  - tiles 1-4 ($0020-$009F): byte k = k x 37 (mod 256), every row of every plane different;
;  - the name table at $3800, 32 x 28 words: word n's tile is 1 + (e AND 3) and its high byte
;    (e SHR 1) AND $1E (h flip, v flip, palette 1, priority from e's bits 2-5), e = 7n mod 256;
;
; then scrolls 13 right (a column and 5 pixels) and 21 down with the top two rows locked and the
; left column blank (register 0 = $64), turns the display on and spins. $C000-$C001 hold $600D
; (little-endian: $0D, $60) once the display is on.
;
;   necro -t sms -o vdp_render.sms tests/vm/sms/vdp_render.s

RESULT  = $C000                 ; 2 bytes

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
        LD HL,$C000             ; CRAM
        CALL ctrl
        LD B,32
        XOR A
        LD E,A
.cram:  LD A,E
        AND $3F
        OUT (VDPDATA),A
        LD A,E
        ADD A,11
        LD E,A
        DJNZ .cram

        LD HL,$0020 | $4000     ; tiles 1-4
        CALL ctrl
        LD B,128
        XOR A
.tiles: OUT (VDPDATA),A
        ADD A,37
        DJNZ .tiles

        LD HL,$3800 | $4000     ; the name table
        CALL ctrl
        LD BC,32 * 28
        LD E,0
.names: LD A,E
        AND 3
        INC A
        OUT (VDPDATA),A
        LD A,E
        RRCA
        AND $1E
        OUT (VDPDATA),A
        LD A,E
        ADD A,7
        LD E,A
        DEC BC
        LD A,B
        OR C
        JR NZ,.names

        LD HL,regs
        LD B,regs_end - regs
        LD C,VDPCTRL
        OTIR

        LD HL,$600D
        LD (RESULT),HL
.spin:  JR .spin

; Control port word HL: low byte first.
ctrl:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OUT (VDPCTRL),A
        RET

regs:
        .db $64,CMD_REG|0       ; mode 4, top two rows locked, left column blank
        .db $03,CMD_REG|7       ; the backdrop: sprite colour 3
        .db 13,CMD_REG|8        ; scrolled 13 right
        .db 21,CMD_REG|9        ; and 21 down
        .db $C0,CMD_REG|1       ; the display on
regs_end:
