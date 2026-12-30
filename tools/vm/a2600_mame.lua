-- tools/vm/compare_a2600.py (compare.py --target atari2600): MAME's half. Run with
-- `mame a2600 -cart ROM.bin -autoboot_script` this file, after compare_a2600.py has replaced the
-- {PLACEHOLDERS}:
--
--   {FRAMES}   how many frames to run: the script stops at the end of that frame (the screen's
--              frame number, which counts from 0 at power-on; the screen runs its frames whether
--              the program sends VSYNC or not)
--   {SNAPSHOT} true to save a snapshot of the screen as well (in -snapshot_directory)
--   {OUT}      where the RIOT's 128 bytes of RAM ($80-$FF, read through the CPU's program space) go
--
-- The RIOT's RAM is plain memory to the CPU's program space, so reading it has no side effects.

local screen = manager.machine.screens[":screen"]
sub = emu.add_machine_frame_notifier(function()
    if screen:frame_number() < {FRAMES} then
        return
    end
    local mem = manager.machine.devices[":maincpu"].spaces["program"]
    local f = assert(io.open("{OUT}", "wb"))
    for a = 0x80, 0xFF do
        f:write(string.char(mem:read_u8(a)))
    end
    f:close()
    if {SNAPSHOT} then
        manager.machine.video:snapshot()
    end
    manager.machine:exit()
end)
