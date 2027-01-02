; Minimal Game Boy Color boot ROM for emulator tests: its first 256 bytes, where all of it is. The console's own has
; 1792 more, after the cartridge's header (gbc_boot.2), which can be anything here. As dmg_boot.s, with the registers'
; values of the Color: A is $11, by which programs know it.
;
;   necro -t gameboy -o gbc_boot.1 gbc_boot.s

.org $0 $FF
    LD SP,$FFFE
    LD A,$FC
    LDH (BGP),A
    LD A,$91
    LDH (LCDC),A
    LD HL,$1180
    PUSH HL
    POP AF
    LD BC,$0000
    LD DE,$FF56
    LD HL,$000D
    JP handover

.goto $FE              ; the last instruction must end exactly at $0100
handover:
    LDH ($50),A        ; not 0: unmap the boot ROM, execution continues at $0100
