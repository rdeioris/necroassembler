; The VDP's ports on every model (crates/necro-vm/tests/sms_programs.rs): VRAM written and read
; back, the read buffer, the command latch, register writes, CRAM. CRAM can't be read through the
; ports: the test reads it from the machine. $C000-$C001 hold $600D (little-endian: $0D, $60), or
; the number of the first check that failed in $C000 with $00 in $C001.
;
;  1  256 bytes written to VRAM from $1F80 (across $2000) read back the same
;  2  a read command (code 0) fetches its first byte at once: reads give $1F80, $1F81, ...
;  3  a data port write loads the read buffer: the read after it gives the written byte, and the
;     write went to VRAM
;  4  the address wraps at 16 KB: written at $3FFF then $0000, read back from $3FFF
;  5  a status read clears the command latch: after a lone first byte and a status read, a whole
;     command still sets the address it says
;  6  a register write sets the address too: the data written after "$34 then $8A" (register 10)
;     lands at $0A34
;
; CRAM (checked by the test): colours $3F $15 $2A at 0-2 and $01 at 31 written byte by byte; then
; on the Game Gear the even byte $12 at 8 alone (only latched: 8-9 stay 0) and the pair $34 $0F at
; 10-11 (written), on the Master System the same bytes land as they are written.
;
;   necro -t sms -o vdp_ports.sms tests/vm/sms/vdp_ports.s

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
        LD D,1                  ; check 1
        LD HL,$1F80
        CALL vram_write
        LD B,0
        XOR A
.fill:  OUT (VDPDATA),A
        ADD A,7
        DJNZ .fill
        LD HL,$1F80
        CALL vram_read
        LD B,0
        LD E,0
.back:  IN A,(VDPDATA)
        CP E
        JP NZ,fail
        LD A,E
        ADD A,7
        LD E,A
        DJNZ .back

        INC D                   ; check 2
        LD HL,$1F80
        CALL vram_read
        IN A,(VDPDATA)
        OR A                    ; $1F80 holds 0
        JP NZ,fail
        IN A,(VDPDATA)
        CP 7                    ; $1F81 holds 7
        JP NZ,fail

        INC D                   ; check 3
        LD HL,$1F80
        CALL vram_read          ; buffer = 0, the address $1F81
        LD A,$5A
        OUT (VDPDATA),A         ; to $1F81; the buffer = $5A, the address $1F82
        IN A,(VDPDATA)
        CP $5A
        JP NZ,fail
        LD HL,$1F81
        CALL vram_read
        IN A,(VDPDATA)
        CP $5A
        JP NZ,fail

        INC D                   ; check 4
        LD HL,$3FFF
        CALL vram_write
        LD A,$A1
        OUT (VDPDATA),A
        LD A,$A2
        OUT (VDPDATA),A
        LD HL,$3FFF
        CALL vram_read
        IN A,(VDPDATA)
        CP $A1
        JP NZ,fail
        IN A,(VDPDATA)
        CP $A2
        JP NZ,fail

        INC D                   ; check 5
        LD A,$77                ; a lone first byte ...
        OUT (VDPCTRL),A
        IN A,(VDPCTRL)          ; ... forgotten
        LD HL,$1F82
        CALL vram_write         ; a whole command: $82 then $5F
        LD A,$C3
        OUT (VDPDATA),A
        LD HL,$1F82
        CALL vram_read
        IN A,(VDPDATA)
        CP $C3
        JP NZ,fail

        INC D                   ; check 6
        LD A,$34
        OUT (VDPCTRL),A
        LD A,CMD_REG|10
        OUT (VDPCTRL),A
        LD A,$E7
        OUT (VDPDATA),A
        LD HL,$0A34
        CALL vram_read
        IN A,(VDPDATA)
        CP $E7
        JP NZ,fail

        LD HL,0                 ; CRAM, for the test to read
        CALL cram_write
        LD A,$3F
        OUT (VDPDATA),A
        LD A,$15
        OUT (VDPDATA),A
        LD A,$2A
        OUT (VDPDATA),A
        LD HL,31
        CALL cram_write
        LD A,$01
        OUT (VDPDATA),A
        LD HL,8
        CALL cram_write
        LD A,$12
        OUT (VDPDATA),A
        LD HL,10
        CALL cram_write
        LD A,$34
        OUT (VDPDATA),A
        LD A,$0F
        OUT (VDPDATA),A

pass:   LD HL,$600D
        LD (RESULT),HL
.halt:  JR .halt

fail:   LD A,D
        LD (RESULT),A
        XOR A
        LD (RESULT+1),A
.halt:  JR .halt

; The VDP's address = HL, for writing VRAM.
vram_write:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OR CMD_VRAM
        OUT (VDPCTRL),A
        RET

; The VDP's address = HL, for reading VRAM (code 0: the first byte is fetched at once).
vram_read:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OUT (VDPCTRL),A
        RET

; The VDP's address = HL, for writing CRAM.
cram_write:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OR CMD_CRAM
        OUT (VDPCTRL),A
        RET
