"""Compatibility with the pre-1.0 pure-Python API.

    from necroassembler.legacy import AssemblerMOS6502
    asm = AssemblerMOS6502()
    asm.assemble('LDA #17')
    asm.assemble('STA $1111')
    asm.link()
    asm.assembled_bytes   # bytearray(b'\\xa9\\x11\\x8d\\x11\\x11')

Source given to `assemble()` is collected and assembled as a whole by `link()`.
"""

from . import assemble as _assemble


class _Legacy:
    target = ""

    def __init__(self):
        self._chunks = []
        self.assembled_bytes = bytearray()
        self.labels = {}

    def assemble(self, code, context=None):
        self._chunks.append(code)
        # keep the old behaviour of having bytes available right away when possible
        try:
            self._link()
        except Exception:
            pass

    def assemble_file(self, filename):
        with open(filename) as f:
            self._chunks.append(f.read())

    def _link(self):
        result = _assemble("\n".join(self._chunks), self.target)
        self.assembled_bytes = bytearray(result.bytes)
        self.labels = dict(result.symbols)

    def link(self, linker=None):
        self._link()

    def save(self, filename):
        with open(filename, "wb") as f:
            f.write(self.assembled_bytes)

    @classmethod
    def main(cls):
        import sys

        *sources, destination = sys.argv[1:]
        asm = cls()
        for s in sources:
            asm.assemble_file(s)
        asm.link()
        asm.save(destination)


class AssemblerMOS6502(_Legacy):
    target = "6502"


class AssemblerZ80(_Legacy):
    target = "z80"


class AssemblerLR35902(_Legacy):
    target = "lr35902"


class AssemblerGameboy(_Legacy):
    target = "gameboy"


class AssemblerNES(_Legacy):
    target = "nes"


class AssemblerSegaMasterSystem(_Legacy):
    target = "sms"


class AssemblerMC68000(_Legacy):
    target = "68000"


class AssemblerGenesis(_Legacy):
    target = "genesis"


class AssemblerAmiga(_Legacy):
    target = "amiga"


class AssemblerThumb(_Legacy):
    target = "thumb"


class AssemblerARM(_Legacy):
    target = "arm"


class AssemblerGBA(_Legacy):
    target = "gba"


class AssemblerPowerPC(_Legacy):
    target = "ppc"


class AssemblerGameCube(_Legacy):
    """The GameCube (and the Wii): `save()` writes a DOL."""

    target = "gamecube"


class AssemblerPSX(_Legacy):
    """The PlayStation: `save()` writes a PS-X EXE."""

    target = "psx"


class AssemblerIntel8086(_Legacy):
    """The 8086 in NASM syntax."""

    target = "8086"


class AssemblerDOS(_Legacy):
    """MS-DOS: `save()` writes a .COM program, loaded at offset 0x100."""

    target = "dos"


# the name had a typo in the pure-Python version
AssemberPSX = AssemblerPSX
