; Stand-in for the Master System's BIOS, written for this project, for MAME's Master System and
; Game Gear drivers (tools/vm/compare.py), which want a BIOS: it leaves the machine in the state
; necro-vm's `Sms::new` starts in (crates/necro-vm/src/sms/mod.rs lists it), and hands over at
; once. Sega's BIOS shows its logo and checks the cartridge's header first; this one checks
; nothing.
;
; It sets the VDP's eleven registers (mode 4, display off, 192 lines: the values
; docs/reference/sms.md recommends; SMS Power doesn't document what Sega's BIOSes leave), clears
; the 8 KB of RAM, sets the mapper to 0/0/1/2 (its power-on values, SMS Power's Mapper page), port
; $3F to all inputs, and every register to a known value. Writing port $3E to enable the
; cartridge unmaps the BIOS's own code, so the last two instructions run from RAM: a trampoline
; at $DFF0 writes $3E and returns, through $0000 left at $DFEE, to the cartridge's $0000.
;
; At the cartridge's first instruction: PC $0000, SP $DFF0, AF $AB44, BC DE HL IX IY and the
; alternate set 0, I 0, R 4, interrupt mode 0, interrupts disabled. RAM is 0 but for the
; trampoline (D3 3E C9 at $DFF0) and the mapper's copy (00 00 01 02 at $DFFC). Port $3E is $AB:
; the cartridge, RAM and I/O chip enabled, the BIOS, card and expansion slots disabled (SMS
; Power's Port3E page: every bit active low, 7 expansion, 6 cartridge, 5 card, 4 RAM, 3 BIOS,
; 2 I/O; bits 1-0 unknown, left 1).
;
;   necro -t sms -o sms_bios.sms tests/emulator/support/sms_bios.s

TRAMPOLINE      = $DFF0                 ; also the cartridge's stack pointer
MEMCTL          = $3E
IOCTL           = $3F
MEMCTL_CART     = $AB                   ; cartridge, RAM and I/O on; BIOS, card, expansion off

        DI                              ; interrupt mode stays 0, as the reset left it
        LD SP,TRAMPOLINE

        LD HL,vdp_registers             ; value, then CMD_REG | register, eleven times
        LD BC,22<<8 | VDPCTRL
        OTIR

        LD A,$FF                        ; TH and TR of both pads: inputs
        OUT (IOCTL),A

        LD HL,RAM                       ; RAM: all 0
        LD DE,RAM+1
        LD BC,$1FFF
        LD (HL),0
        LDIR

        XOR A                           ; the mapper's power-on banks; the writes land in RAM's
        LD (MAPPER_CTRL),A              ; last four bytes too
        LD (MAPPER_SLOT0),A
        INC A
        LD (MAPPER_SLOT1),A
        INC A
        LD (MAPPER_SLOT2),A

        LD HL,trampoline                ; the hand-over, run from RAM
        LD DE,TRAMPOLINE
        LD BC,trampoline_end-trampoline
        LDIR

        LD HL,0                         ; every register known: AF' and the alternate set,
        PUSH HL                         ; IX, IY, BC, DE, HL 0 (the push leaves $0000 at $DFEE,
        POP AF                          ; the trampoline's return address)
        EX AF,AF'
        LD BC,0
        LD DE,0
        EXX
        LD BC,0
        LD DE,0
        LD HL,0
        LD IX,0
        LD IY,0
        LD SP,TRAMPOLINE-2
        XOR A                           ; F = $44 from here on
        LD R,A                          ; R = 0; four more M1s to the cartridge's first: 4
        LD A,MEMCTL_CART
        JP TRAMPOLINE

trampoline:
        OUT (MEMCTL),A                  ; the cartridge in, this ROM out
        RET                             ; to $0000, SP = $DFF0
trampoline_end:

vdp_registers:
        .db $04,CMD_REG|0               ; mode 4
        .db $80,CMD_REG|1               ; display off, no frame interrupt, 192 lines, 8x8 sprites
        .db $FF,CMD_REG|2               ; name table at $3800
        .db $FF,CMD_REG|3               ; colour table: unused in mode 4, all bits set
        .db $FF,CMD_REG|4               ; pattern table: the same
        .db $FF,CMD_REG|5               ; sprite attribute table at $3F00
        .db $FB,CMD_REG|6               ; sprite tiles at $0000
        .db $00,CMD_REG|7               ; border: sprite palette colour 0
        .db $00,CMD_REG|8               ; X scroll
        .db $00,CMD_REG|9               ; Y scroll
        .db $FF,CMD_REG|10              ; line counter
