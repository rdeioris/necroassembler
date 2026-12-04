"""necroassembler: assemblers for old CPUs and consoles.

>>> from necroassembler import assemble
>>> assemble("LDA #$11\\nSTA $1111", "6502").bytes
b'\\xa9\\x11\\x8d\\x11\\x11'
"""

from dataclasses import dataclass, field
from typing import Dict, List, Mapping, Optional, Tuple, Union

from . import _necro
from ._necro import mnemonics

__version__ = _necro.__version__

__all__ = ["assemble", "assemble_file", "targets", "mnemonics", "Result", "Diagnostic", "AssemblyError"]


@dataclass
class Diagnostic:
    severity: str
    file: str
    line: int
    column: int
    length: int
    message: str
    text: str

    def __str__(self) -> str:
        return self.text


class AssemblyError(Exception):
    """Raised when the source does not assemble. `diagnostics` lists every error."""

    def __init__(self, diagnostics: List[Diagnostic]):
        self.diagnostics = diagnostics
        super().__init__("\n".join(d.text for d in diagnostics))


@dataclass
class Result:
    bytes: bytes
    symbols: Dict[str, int]
    #: (file, line, address, offset in output, length) per statement
    listing: List[Tuple[str, int, int, int, int]]
    warnings: List[Diagnostic] = field(default_factory=list)


def _diag(d: dict) -> Diagnostic:
    return Diagnostic(**d)


def assemble(
    source: str,
    target: str,
    files: Optional[Mapping[str, Union[bytes, str]]] = None,
    filename: str = "<input>",
    defines: Optional[Mapping[str, int]] = None,
    include_paths: Optional[List[str]] = None,
) -> Result:
    """Assembles `source` for `target` (a CPU such as "z80" or a platform such as "gameboy").

    `.include`/`.incbin` read from `files` (name -> contents) when given, otherwise from the
    filesystem relative to `filename` and `include_paths`.
    """
    if files is not None:
        files = {k: v.encode() if isinstance(v, str) else bytes(v) for k, v in files.items()}
    r = _necro.assemble(source, target, files, filename, dict(defines or {}), include_paths)
    if not r["ok"]:
        raise AssemblyError([_diag(d) for d in r["diagnostics"]])
    return Result(r["bytes"], r["symbols"], r["listing"], [_diag(d) for d in r["warnings"]])


def assemble_file(path: str, target: str, **kwargs) -> Result:
    with open(path, encoding="utf-8", errors="replace") as f:
        return assemble(f.read(), target, filename=path, **kwargs)


def targets() -> List[Tuple[str, str, bool]]:
    """(name, description, is_platform) for every CPU and platform."""
    return _necro.targets()
