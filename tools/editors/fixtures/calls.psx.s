# A call and a return, for the debugger tests: `double` doubles $a0 into $v0.

start:  li      $s0, 0                  # @start
        jal     double                  # @call
        li      $a0, 21                 # @delay
        move    $s0, $v0                # @after

loop:   j       loop                    # @loop
        nop

double: addu    $v0, $a0, $a0           # @double
        jr      $ra                     # @return
        nop                             # @retdelay

# nothing after this line assembles                                    @nocode
