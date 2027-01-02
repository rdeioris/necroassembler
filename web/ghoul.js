// Ghoul in the playground, with no DOM: compiling a program and assembling what comes out, and the
// program each target starts from.

/** The name of the program in the editor, which its errors and its listing's origins give. */
export const GHOUL_MAIN = "main.ghoul";

/**
 * Compiles `source` for `target` and assembles the result; `necro` is the WASM module. Returns what
 * assemble() does, with `asm`, the assembly (missing when the program doesn't compile), and the
 * compiler's warnings before the assembler's. Errors are at their lines in the Ghoul source.
 */
export function buildGhoul(necro, source, target, files) {
  const g = necro.compile_ghoul(source, target, files, { name: GHOUL_MAIN });
  if (!g.ok) return g;
  const r = necro.assemble(g.asm, target, files, {});
  return r.ok ? { ...r, asm: g.asm, warnings: [...g.warnings, ...r.warnings] } : { ...r, asm: g.asm };
}

/** The program each target Ghoul compiles for starts from. */
export const STARTERS = {
  genesis: `// Mega Drive: a sprite that bounces around the screen.
cartridge { title: "MOVING SPRITE" }

const VDP_COMMAND: *u32 = $C00004
const VDP_LONG: *u32 = $C00000
const SPRITES: u16 = 0xF000
const BALL_TILE: u16 = 1

const vdp_setup: [u16; 14] = [
    0x8004, 0x8104, 0x8230, 0x8300, 0x8407, 0x8578, 0x8700,
    0x8B00, 0x8C81, 0x8D3D, 0x8F02, 0x9001, 0x9100, 0x9200,
]
const palette: [u16; 4] = [0x0400, 0x0000, 0x000E, 0x0EEE]
const ball_art: [u32; 8] = [
    0x00111100, 0x01222210, 0x12332221, 0x12322221,
    0x12222221, 0x12222221, 0x01222210, 0x00111100,
]

struct Ball { x: i16, y: i16, dx: i16, dy: i16 }

let ball: Ball = Ball { x: 100, y: 60, dx: 2, dy: 1 }
let frames: u16

interrupt vblank @ $78 { frames += 1 }

fn vram(address: u16) {
    *VDP_COMMAND = 0x40000000 | ((address & 0x3FFF) as u32 << 16) | ((address >> 14) as u32)
}

fn setup() {
    if *IO_VERSION & 0x0F != 0 { *TMSS = 0x53454741 }   // "SEGA"
    let status = *VDP_CTRL
    for r in vdp_setup { *VDP_CTRL = *r }
    vram(0)
    for i in 0..0x8000 { *VDP_DATA = 0 }
    *VDP_COMMAND = 0x40000010
    for i in 0..40 { *VDP_DATA = 0 }
    *VDP_COMMAND = 0xC0000000
    for c in palette { *VDP_DATA = *c }
    vram(BALL_TILE * 32)
    for row in ball_art { *VDP_LONG = *row }
}

fn update(b: *Ball) {
    b->x += b->dx
    b->y += b->dy
    if b->x <= 0 || b->x >= 312 { b->dx = -b->dx }
    if b->y <= 0 || b->y >= 216 { b->dy = -b->dy }
}

fn draw(b: *Ball) {
    vram(SPRITES)
    *VDP_DATA = (b->y + 128) as u16
    *VDP_DATA = 0
    *VDP_DATA = BALL_TILE
    *VDP_DATA = (b->x + 128) as u16
}

fn main() {
    setup()
    draw(&ball)
    *VDP_CTRL = 0x8164
    asm { andi.w #$F8FF,sr }
    while true {
        update(&ball)
        let now = frames
        while frames == now {}
        draw(&ball)
    }
}
`,
  amiga: `// Amiga: a copper bar that moves up and down.
const LEVEL3: *addr = $6C
const TOP: u16 = 60
const END: u32 = 0xFFFFFFFE
const bar: [u16; 6] = [0x0040, 0x0080, 0x00F0, 0x0080, 0x0040, 0x0113]

let copper: [u32; 14]
let bar_y: u16 = TOP
let down: bool = true

fn move(reg: addr, value: u16) -> u32 { return ((reg as u32 & 0x1FE) << 16) | value as u32 }
fn wait(line: u16) -> u32 { return (line as u32 << 24) | 0x0007FFFE }

fn build_copper() {
    copper[0] = move(COLOR00, 0x0113)
    for i in 0..6 {
        copper[i * 2 + 1] = wait(TOP + i as u16)
        copper[i * 2 + 2] = move(COLOR00, bar[i])
    }
    copper[13] = END
}

interrupt vblank @ $6C {
    *INTREQ = 0x0020
    if down { bar_y += 1 } else { bar_y -= 1 }
    if bar_y == 200 { down = false }
    if bar_y == TOP { down = true }
    for i in 0..6 { copper[i * 2 + 1] = wait(bar_y + i as u16) }
}

fn main() {
    *INTENA = 0x7FFF
    *DMACON = 0x7FFF
    asm {
        move.l #.super,$80
        trap #0
    .super:
        move.w #$2700,sr
        move.l usp,a0
        move.l a0,sp
    }
    *LEVEL3 = vblank
    build_copper()
    *BPLCON0 = 0x0200
    *COP1LC = &copper
    *COPJMP1 = 0
    *DMACON = 0x8280
    *INTENA = 0xC020
    asm { andi.w #$F8FF,sr }
    while true {}
}
`,
  neogeo: `// Neo Geo: a sprite that the stick moves.
cartridge { name: "MOVING SPRITE", ngh: 0x1234 }

// Places in video memory, which the CPU only reaches through REG_VRAMADDR and REG_VRAMRW
const SCB1: u16 = 0x0000                // each sprite's tiles
const SCB2: u16 = 0x8000                // its size
const SCB3: u16 = 0x8200                // its line and its height
const SCB4: u16 = 0x8400                // its column
const BALL: u16 = 1                     // the sprite

const colours: [u16; 4] = [0x8000, 0x7FFF, 0x0F40, 0x0820]

const ball: [u8; 128] in crom = [       // in the video chip's ROM, which the CPU can't read
    0x03, 0x00, 0x03, 0x00, 0x0E, 0x00, 0x0F, 0x00, 0x30, 0x00, 0x3F, 0x00, 0x20, 0x00, 0x3F, 0x00,
    0x40, 0x00, 0x7F, 0x00, 0x40, 0x00, 0x7F, 0x00, 0xC0, 0x00, 0xFF, 0x00, 0xC0, 0x00, 0xFF, 0x00,
    0xC0, 0x00, 0xFF, 0x00, 0xC0, 0x00, 0xFF, 0x00, 0x60, 0x00, 0x7F, 0x00, 0x70, 0x00, 0x7F, 0x00,
    0x38, 0x00, 0x3F, 0x00, 0x3C, 0x00, 0x3F, 0x00, 0x0F, 0x00, 0x0F, 0x00, 0x03, 0x00, 0x03, 0x00,
    0xC0, 0x00, 0xC0, 0x00, 0x70, 0x00, 0xF0, 0x00, 0x0C, 0x00, 0xFC, 0x00, 0x74, 0x00, 0x8C, 0x00,
    0xFA, 0x00, 0x06, 0x00, 0xFA, 0x00, 0x06, 0x00, 0xFB, 0x00, 0x07, 0x00, 0x71, 0x00, 0x8F, 0x00,
    0x01, 0x00, 0xFF, 0x00, 0x03, 0x00, 0xFF, 0x00, 0x02, 0x00, 0xFE, 0x00, 0x02, 0x00, 0xFE, 0x00,
    0x04, 0x00, 0xFC, 0x00, 0x0C, 0x00, 0xFC, 0x00, 0xF0, 0x00, 0xF0, 0x00, 0xC0, 0x00, 0xC0, 0x00,
]

let x: i16 = 152
let y: i16 = 104
let frames: u16

interrupt vblank @ $64 {
    *REG_IRQACK = 4                     // acknowledges it
    *REG_DIPSW = 0                      // a machine that misses this for eight frames resets
    frames += 1
}

fn video(at: u16, value: u16) {
    *REG_VRAMADDR = at
    *REG_VRAMRW = value
}

fn main() {
    for i in 0..4 as u16 { PALETTES[16 + i] = colours[i] }
    *BACKDROP = 0x0135
    *REG_VRAMMOD = 1
    video(SCB1 + BALL * 64, (&ball as u32 >> 7) as u16)     // the tile's number: 128 bytes each
    video(SCB1 + BALL * 64 + 1, 0x0100)                     // palette 1
    video(SCB2 + BALL, 0x0FFF)                              // full size
    asm { andi.w #$F8FF,sr }            // the CPU takes interrupts from here
    while true {
        let now = frames
        while frames == now {}
        video(SCB3 + BALL, (496 - y) as u16 << 7 | 1)       // one tile high
        video(SCB4 + BALL, x as u16 << 7)
        let pad = ~*REG_P1CNT           // a 1 for what is held: up, down, left, right
        if pad & 1 != 0 && y > 0 { y -= 2 }
        if pad & 2 != 0 && y < 208 { y += 2 }
        if pad & 4 != 0 && x > 0 { x -= 2 }
        if pad & 8 != 0 && x < 304 { x += 2 }
    }
}
`,
  psx: `// PlayStation: a square that bounces around the screen.
const VECTOR: *u32 = $A0000080          // the exception vector, past the cache

struct Square { x: i16, y: i16, dx: i16, dy: i16 }

let square: Square = Square { x: 40, y: 30, dx: 2, dy: 1 }
let frames: u32

interrupt exception @ $80000080 {
    let why = *I_STAT & *I_MASK
    *I_STAT = ~why                      // a 0 acknowledges
    if why & 1 != 0 { frames += 1 }     // the vertical blank
}

fn hook() {
    asm { mtc0 $zero,$12 }              // the CPU takes no interrupts
    *I_MASK = 0
    *I_STAT = 0
    VECTOR[0] = 0x08000000 | ((exception as u32 >> 2) & 0x03FFFFFF)     // j exception
    VECTOR[1] = 0                                                       // nop
    asm {                               // the cache may hold the old vector: run something else
        li   $t0,0xA000F080             // that uses the same place in it
        li   $t1,0x03E00008             // jr $ra
        sw   $t1,0($t0)
        sw   $zero,4($t0)
        li   $t0,0x8000F080
        jalr $t0
        nop
    }
}

fn command(word: u32) {
    while *GPUSTAT & 0x04000000 == 0 {} // the GPU takes a new command
    *GP0 = word
}

fn move(s: *Square) {
    s->x += s->dx
    s->y += s->dy
    if s->x <= 0 || s->x >= 304 { s->dx = -s->dx }
    if s->y <= 0 || s->y >= 224 { s->dy = -s->dy }
}

fn main() {
    hook()
    *GP1 = 0                            // reset
    *GP1 = 0x06C60260                   // where the picture is on the screen
    *GP1 = 0x07040010
    *GP1 = 0x08000001                   // 320x240
    command(0xE1000400)
    *I_MASK = 1                         // the vertical blank
    asm {
        li   $t0,0x0401
        mtc0 $t0,$12                    // the CPU takes interrupts from here
    }
    let top: u32 = 240                  // the buffer being drawn: line 0 or 240
    while true {
        command(0xE3000000 | top << 10)
        *GP0 = 0xE4000000 | (top + 239) << 10 | 319
        *GP0 = 0xE5000000 | top << 11
        command(0x02402010)             // clear it
        *GP0 = top << 16
        *GP0 = 0x00F00140
        move(&square)
        command(0x604080FF)             // the square
        *GP0 = (square.y as u32) << 16 | square.x as u32
        *GP0 = 0x00100010
        let now = frames
        while frames == now {}
        *GP1 = 0x03000000               // the display on, showing it
        *GP1 = 0x05000000 | top << 10
        top = 240 - top
    }
}
`,
  snes: `// Super Nintendo: a sprite that the pad moves.
cartridge { title: "MOVING SPRITE" }

const PPU: *u8 = $2101
const VMADD: *u16 = $2116               // VMADDL and VMADDH as one
const A1T0: *u16 = $4302
const DAS0: *u16 = $4305
const PAD: *u16 = $4218                 // JOY1L and JOY1H

struct Sprite { x: u8, y: u8, tile: u8, flags: u8 }

const colours: [u16; 4] = [0, 0x7FFF, 0x001F, 0x03E0]
const tiles: [u8; 32] in far = asm {    // in a bank after the first
    .db $3C,$00,$7E,$00,$DB,$24,$DB,$24,$FF,$00,$FF,$00,$FF,$00,$DB,$00
    .fill 16
}

let ghost: Sprite = Sprite { x: 120, y: 100, tile: 0, flags: 0x30 }
let frames: u16

interrupt vblank @ $FFEA {
    let ignored = *RDNMI                // acknowledges it
    frames += 1
}

fn upload(from: *far u8, to: u16, len: u16) {
    *VMADD = to
    *DMAP0 = 1                          // two registers in turn
    *BBAD0 = 0x18                       // VMDATAL and VMDATAH
    *A1T0 = from as u32 as u16
    *A1B0 = (from as u32 >> 16) as u8   // the bank
    *DAS0 = len
    *MDMAEN = 1
}

fn main() {
    *INIDISP = 0x80                     // the screen off
    *NMITIMEN = 0
    for i in 0..0x33 {                  // the PPU's registers start with anything in them
        PPU[i] = 0
        PPU[i] = 0
    }
    *OAMADDL = 0
    *OAMADDH = 0
    for i in 0..128 {                   // every sprite below the screen
        *OAMDATA = 0
        *OAMDATA = 224
        *OAMDATA = 0
        *OAMDATA = 0
    }
    for i in 0..32 { *OAMDATA = 0 }
    *VMAIN = 0x80
    *CGADD = 128
    for c in colours {
        *CGDATA = *c as u8
        *CGDATA = (*c >> 8) as u8
    }
    upload(&tiles[0], 0, 32)
    *TM = 0x10                          // sprites only
    *NMITIMEN = 0x81                    // an NMI each vblank, and the pads read
    *INIDISP = 0x0F
    while true {
        let now = frames
        while frames == now {}
        *OAMADDL = 0
        *OAMADDH = 0
        *OAMDATA = ghost.x
        *OAMDATA = ghost.y
        *OAMDATA = ghost.tile
        *OAMDATA = ghost.flags
        while *HVBJOY & 1 != 0 {}       // the pads are being read
        let pad = *PAD
        if pad & 0x0100 != 0 { ghost.x += 1 }
        if pad & 0x0200 != 0 { ghost.x -= 1 }
    }
}
`,
  gameboy: `// Game Boy: a sprite that the pad moves.
cartridge { title: "MOVING SPRITE" }

struct Sprite { y: u8, x: u8, tile: u8, flags: u8 }

const SPRITES: *Sprite = $FE00          // 40 of them
const TILES: *u8 = $8000
const MAP: *u8 = $9800

const tile: [u8; 16] = [
    0x3C, 0, 0x7E, 0, 0xDB, 0x24, 0xDB, 0x24, 0xFF, 0, 0xFF, 0, 0xFF, 0, 0xDB, 0,
]

let ghost: Sprite = Sprite { y: 80, x: 84, tile: 1, flags: 0 }      // from 16 lines over the screen, and 8 to its left
let frames: u8

interrupt vblank @ $40 { frames += 1 }

fn main() {
    while *LY != 144 {}                 // the LCD only goes off in the vertical blank
    *LCDC = 0
    for i in 0..16 {
        TILES[i] = 0                    // tile 0 is empty,
        TILES[i + 16] = tile[i]         // and 1 the ghost
    }
    for i in 0..1024 { MAP[i] = 0 }     // the maker's logo goes
    for i in 0..40 { SPRITES[i].y = 0 }
    *SCY = 0
    *BGP = 0xE4                         // each colour's shade, 0 the lightest
    *OBP0 = 0xE4
    *IE = 1                             // the vertical blank's interrupt
    *LCDC = 0x93                        // the LCD on, with the background and the sprites
    asm { EI }
    while true {
        let now = frames
        while frames == now {}
        *SPRITES = ghost                // sprites and tiles are only open in the blank
        *JOYP = 0x20                    // the pad, not the buttons
        let pad = *JOYP
        pad = *JOYP                     // it takes a moment to answer
        if pad & 1 == 0 { ghost.x += 1 }                    // a 0 is pressed
        if pad & 2 == 0 { ghost.x -= 1 }
        if pad & 4 == 0 { ghost.y -= 1 }
        if pad & 8 == 0 { ghost.y += 1 }
    }
}
`,
  nes: `// NES: the background goes through the colours, one every 16 frames.
cartridge { prg_roms: 1, chr_roms: 0 }

let frames: u8

interrupt nmi @ $FFFA {
    frames += 1
    *PPUADDR = 0x3F
    *PPUADDR = 0
    *PPUDATA = 0x11 + (frames >> 4) % 12
    *PPUADDR = 0
    *PPUADDR = 0
}

fn wait_vblank() { while *PPUSTATUS & 0x80 == 0 {} }

fn main() {
    *JOY2 = 0x40                // no interrupts from the sound chip
    *DMC_FREQ = 0
    *PPUCTRL = 0
    *PPUMASK = 0
    let stale = *PPUSTATUS      // the flag can be set at power-on: reading clears it
    wait_vblank()
    wait_vblank()
    *PPUADDR = 0x20
    *PPUADDR = 0
    for i in 0..2048 { *PPUDATA = 0 }
    *PPUMASK = 0x08
    *PPUCTRL = 0x80
    while true {}
}
`,
  atari2600: `// Atari 2600: a frame of 262 lines, with a colour per line that scrolls.
let shift: u8

fn lines(count: u8) { for i in 0..count { *WSYNC = 0 } }

fn main() {
    while true {
        *VSYNC = 2
        lines(3)
        *VSYNC = 0
        *VBLANK = 2
        lines(37)
        *VBLANK = 0
        for line in 0..192 {
            *WSYNC = 0
            *COLUBK = line + shift
        }
        *VBLANK = 2
        shift += 1
        lines(30)
    }
}
`,
  apple2: `// Apple II+: HELLO on the text screen, then the keys typed.
const message: [u8; 5] = ['H', 'E', 'L', 'L', 'O']

let screen: [u8; 1024] @ $0400

fn main() {
    for i in 0..1024 { screen[i] = 0xA0 }
    for i in 0..5 { screen[i] = message[i] | 0x80 }
    while true {
        let key = *KBD
        if key & 0x80 != 0 {
            screen[128] = key
            *KBDSTRB = 0
        }
    }
}
`,
  c64: `// Commodore 64: HELLO, and a border colour a frame.
const message: [u8; 5] = [8, 5, 12, 12, 15]     // in the screen's own codes

let screen: [u8; 1000] @ $0400
let colours: [u8; 1000] @ $D800
let border: u8

fn main() {
    for i in 0..1000 {
        screen[i] = 32
        colours[i] = 1
    }
    for i in 0..5 { screen[i] = message[i] }
    while true {
        while *RASTER != 251 {}
        border += 1
        *EXTCOL = border
        while *RASTER == 251 {}
    }
}
`,
};
