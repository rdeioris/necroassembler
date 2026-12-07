# Checks for the necro-vm test programs. `expect` compares a register with a value and, if they
# differ, reports the check's number; `pass` reports 600Dh. A report writes RESULT and stops
# there. $k0 and $k1 are used, so exception handlers must not expect them preserved.

RESULT = 0x801F0000

.macro expect reg, value, id
        li      $k1, value
        bne     reg, $k1, report
        li      $k0, id                 # delay slot: the check's number
.endmacro

.macro pass
        b       report
        li      $k0, 0x600D
.endmacro

# Placed once, after the checks.
.macro report_here
report: la      $k1, RESULT
        sw      $k0, 0($k1)
hang:   b       hang
        nop
.endmacro
