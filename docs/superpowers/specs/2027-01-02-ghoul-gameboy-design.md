# Ghoul on the Game Boy — design

Date: 2027-01-02. The target and its two open points, the Game Boy Color for the example and banks that the program
switches, were decided by the user on that day.

This adds the target `gameboy` to Ghoul, for the Game Boy and the Game Boy Color: their CPU is the same one, the
SM83 (the assembler calls it `lr35902`), and a program chooses the machine with `cgb` in its header. The language stays
as [its spec](2026-12-30-ghoul-language-design.md) describes. This document has only what is new or different.

## Scope

In: the target from the command line, the playground and VS Code; Bomberpunk for the Game Boy Color; a section of the
guide.

Out, for later: functions in banks, and a whole Game Boy in `necro-vm`, so the playground and VS Code build these
programs without running or debugging them.

## The language

| | `gameboy` |
|---|---|
| `*T` and `addr` | 16 bits |
| Byte order | low byte first |
| Struct padding | none |
| `in zp` | the high RAM, `$FF80`-`$FFFE`, which `LDH` reaches |
| Pins | `b c d e` for one byte, `bc de` for two |
| Recursion, and functions shared with a handler | an error, as on the 6502 |
| `in bank(n)` | constants, with n from 1 to 511 |

### Banks

```
cartridge { type: $19 }                 // an MBC5, which switches banks

const ROM_BANK: *u8 = $2000             // where an MBC5 takes the bank's number

const level: [u8; 9000] in bank(2) = asm { .incbin "level.bin" }

fn load() {
    *ROM_BANK = 2
    for i in 0..360 { map[i] = level[i] }
}
```

- `level` is an array like any other, and `&level[0]` a `*u8`. Its address is in `$4000`-`$7FFF`. What is there depends
  on the bank that the program switched in last: the compiler never writes to the cartridge, and doesn't check.
- Constants of the same bank go one after the other, in the order they are declared, so one that follows another stays
  there. `@` can't place them.
- The program and its other constants are in bank 0, up to `$3FFF`, as the rest comes and goes.
- The ROM has a power of two of banks, up to the last that is used.
- `in bank` without a `type` in the `cartridge` block is an error, as a cartridge without a mapper has no banks.
- A handler that switches banks has to know which one to go back to. That is the program's work too.

### `asm`

A block can change every register, A to L and the flags, and must leave the stack as it was. Pinned locals stay in
their registers, where the block can read and change them. Another local that it names is its address in memory:
`LD A,(speed)`.

## What the compiler adds

- Before `main`: the stack at `$E000`, the variables cleared, and their initial values. `main` starts with the LCD on, as
  the machine's own ROM leaves it, and with interrupts off.
- The five interrupt vectors, with a jump to each handler, or to an endless loop where there is none.
- In handlers: `PUSH` and `POP` of the pairs they change, and `RETI`. They don't interrupt each other.
- Routines to multiply, divide, shift by a number that isn't constant, and copy.

OAM DMA, double speed, palettes, VRAM banks and everything else are the program's.

## The backend

The CPU has a few 8-bit registers that pair up, and almost no addressing modes: memory is reached through `HL`, and most
arithmetic goes through `A`. So `A` and `HL` are what the code works with, and values live in B, C, D and E or in
memory with fixed addresses, which functions that never run together share as on the 6502.

1. **Registers.** Each value goes to one of B, C, D and E, or to BC or DE, by how often it is used and how deep in loops,
   and to memory when there is none left. What lives across a call that changes its register is pushed around it where
   that pays.
2. **Selection.** One operation after the other, keeping in mind what A, HL and the zero flag hold.
3. **Passes.** What nothing needs goes, and loads of what another register holds become moves.
4. **Text.** `JR` where it reaches, and `LDH` for the high page.

Memory that the program must be seen to read or write is touched once for each access, the lowest byte first.

## Testing

- `necro-vm` gets the SM83 alone, without a machine around it. Random programs run on it against the evaluator, as for
  the other CPUs.
- The pictures and sounds of the examples are looked at in MAME.
