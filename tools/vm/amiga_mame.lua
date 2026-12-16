-- tools/vm/compare.py --target amiga: MAME's half. Run with `mame a500 -bios kick13 -debug
-- -debugger none -autoboot_script` this file, with our stand-in Kickstart in the kick13 slot
-- (a500/315093-02.u2), after compare.py has replaced the {PLACEHOLDERS}:
--
--   {ENTRY}    the reset PC (hex, from the ROM's second long): the trace starts there, and MAME
--              logs each instruction it runs, with the 68000's cycle count before it ("%d " from
--              tracelog), to {TRACE}
--   {CYCLES}   how many 68000 clocks to run; {CLOCK} the 68000's clock in Hz
--   {SNAPSHOT} true to save a snapshot of the screen as well (in -snapshot_directory)
--   {OUT}      the directory chip.bin goes to: the 512 KB of chip RAM, bytes in address order,
--              read through the 68000's program space once the ROM has turned the overlay off

local dbg = manager.machine.debugger
dbg:command('bpset {ENTRY},1,{trace {TRACE},0,noloop,{tracelog "%d ",totalcycles};bpclear;g}')
dbg:command('g')
sub = emu.add_machine_frame_notifier(function()
    if manager.machine.time:as_double() * {CLOCK} < {CYCLES} then
        return
    end
    dbg:command('trace off')
    local mem = manager.machine.devices[":maincpu"].spaces["program"]
    local f = assert(io.open("{OUT}/chip.bin", "wb"))
    for a = 0, 0x7FFFE, 2 do
        f:write(string.pack(">I2", mem:read_u16(a)))
    end
    f:close()
    if {SNAPSHOT} then
        manager.machine.video:snapshot()
    end
    manager.machine:exit()
end)
