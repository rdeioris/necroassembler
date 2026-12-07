; Logo scroll: the necroassembler logo drifting diagonally across the screen.
; .tiles converts docs/necroassembler_112x16.bmp to 28 tiles, the tile map places them at its
; top-left corner, and the main loop raises SCX and SCY together, polling LY for line 144.
;
;   necro -t gameboy -o logo_scroll.gb examples/gameboy/logo_scroll.s

.org $0000 $7fff ; the size of the cartridge must be 32k (second bank at $4000 can be bank-switched)

.goto $100 ; cartridge header must be at $100
.cartridge
.cartridge_title "NECROBOY"

.goto $150 ; start of the program
LD SP, $FFFE ; setup stack


CALL turn_off_lcd ; before accesing vram we need to turn off the lcd

; file tiles
LD HL, start_of_tiles
LD BC, end_of_tiles-start_of_tiles ; label math is so handy...
LD DE, VRAM
fill_tiles:
LD A, (HL+)
LD (DE), A
INC DE
DEC BC
LD A, B
OR C
JR NZ, fill_tiles

; clear tilemap
LD HL, TMAP0
LD BC, 32*32 ; integers and labels have math by default
clear_tilemap:
LD A, 28 ; '28' is the empty tile (see below)
LD (HL+), A
DEC BC
LD A, B
OR C
JR NZ, clear_tilemap

; fill tilemap
LD HL, start_of_tilemap
LD BC, end_of_tilemap-start_of_tilemap
LD DE, TMAP0
fill_tilemap:
LD A, (HL+)
LD (DE), A
INC DE
DEC BC
LD A, B
OR C
JR NZ, fill_tilemap

CALL turn_on_lcd

XOR A
LD (scroll), A
loop:
CALL wait_vblank
LD A, (scroll)
LD (SCX), A ; increment scroll x
LD (SCY), A ; increment scroll y
INC A
LD (scroll), A
JP loop

wait_vblank:
	LD A, (LY)
	CP 144
	JP NZ, wait_vblank
	RET

turn_off_lcd:
	CALL wait_vblank
	XOR A
	LD (LCDC), A
	RET

turn_on_lcd:
	LD A, %10010001 ; enable lcd and background
	LD (LCDC), A
	RET

start_of_tiles:
.tiles "../../docs/necroassembler_112x16.bmp"
.fill 16 ; this is the tile 28 (empty)
end_of_tiles:

start_of_tilemap: ; the 112x16 logo is 14x2 tiles, at the top left of the 32x32 map
.repeat 14, i
.db i
.endrepeat
.fill 18, 28
.repeat 14, i
.db 14 + i
.endrepeat
end_of_tilemap:

scroll = $C000 ; a byte of work RAM

