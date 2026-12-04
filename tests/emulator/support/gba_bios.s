@ Stand-in for the Game Boy Advance BIOS, for emulator tests (the real one is not free).
@
@ Assemble with `necro -t arm`. Like the real BIOS it sets up the IRQ, supervisor and system
@ mode stacks, starts the cartridge at 0x08000000 in ARM state and system mode, and passes
@ interrupts to the handler whose address is at 0x03007FFC. It does not check the logo, and
@ SWI calls just return.

        .org    0, 0x3fff               @ 16 KiB

        b       reset                   @ reset
        b       $                       @ undefined instruction
        b       swi                     @ software interrupt
        b       $                       @ prefetch abort
        b       $                       @ data abort
        b       $                       @ reserved
        b       irq                     @ IRQ
        b       $                       @ FIQ

reset:
        mov     r0, #0xd2               @ IRQ mode, interrupts off
        msr     cpsr_c, r0
        ldr     sp, =0x03007fa0
        mov     r0, #0xd3               @ supervisor mode
        msr     cpsr_c, r0
        ldr     sp, =0x03007fe0
        mov     r0, #0x1f               @ system mode
        msr     cpsr_c, r0
        ldr     sp, =0x03007f00
        mov     lr, #0x08000000
        bx      lr

irq:
        stmfd   sp!, {r0-r3, r12, lr}
        mov     r0, #0x04000000
        add     lr, pc, #0              @ return to the ldmfd
        ldr     pc, [r0, #-4]           @ 0x03fffffc mirrors 0x03007ffc
        ldmfd   sp!, {r0-r3, r12, lr}
        subs    pc, lr, #4

swi:
        movs    pc, lr
