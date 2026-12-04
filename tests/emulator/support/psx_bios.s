# Stand-in for the PlayStation BIOS, for emulator tests (Sony's BIOS is not free).
#
# Assemble with `necro -t mips -I <dir>`, where <dir> holds program.exe: a PS-X EXE. The ROM
# copies its code to the address in the header, sets the stack and $gp from the header and
# jumps to the entry point. Kernel calls (A0/B0/C0) are not available.

        .set    noreorder
        .org    0xbfc00000, 0xbfc7ffff  # 512 KiB, where the CPU starts

reset:
        la      $t0, exe
        lw      $a0, 0x18($t0)          # destination
        lw      $a1, 0x1c($t0)          # size, a multiple of 2048
        addiu   $t1, $t0, 0x800         # the code follows the header
copy:   lw      $t2, 0($t1)
        addiu   $t1, $t1, 4
        sw      $t2, 0($a0)
        addiu   $a1, $a1, -4
        bne     $a1, $zero, copy
        addiu   $a0, $a0, 4             # delay slot

        lw      $t1, 0x10($t0)          # entry point
        lw      $sp, 0x30($t0)          # stack: base + offset
        lw      $t3, 0x34($t0)
        lw      $gp, 0x14($t0)
        addu    $sp, $sp, $t3
        jr      $t1
        move    $fp, $sp                # delay slot

        .align  4
exe:    .incbin "program.exe"
