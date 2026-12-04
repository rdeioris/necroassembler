; Minimal Game Boy boot ROM for emulator tests (MAME needs one; the original is not
; redistributable). Sets the documented DMG post-boot register values, turns the LCD on,
; unmaps itself by writing 1 to $FF50 and falls through to the cartridge at $0100.
;
;   necro -t gameboy -o dmg_boot.bin dmg_boot.s

.org $0 $FF
    LD SP,$FFFE
    LD A,$FC
    LDH (BGP),A
    LD A,$91
    LDH (LCDC),A
    ; DMG values after the boot ROM: BC=$0013 DE=$00D8 HL=$014D, AF=$01B0 (set at the end)
    LD BC,$0013
    LD DE,$00D8
    LD HL,$014D
    ; F=$B0 (Z, H, C): push AF=$xxB0 via the stack
    PUSH HL
    LD HL,$01B0
    PUSH HL
    POP AF
    POP HL
    JP handover

.goto $FE              ; the last instruction must end exactly at $0100
handover:
    LDH ($50),A        ; A=$01: unmap the boot ROM, execution continues at $0100
