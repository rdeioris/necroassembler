-- tools/vm/compare.py --target nes: MAME's half. Run with `mame nes -cart ROM.nes -autoboot_script`
-- this file, after compare.py has replaced the {PLACEHOLDERS}:
--
--   {FRAMES}   how many frames to run: the script stops at the end of that frame (the screen's
--              frame number, which counts from 0 at power-on)
--   {SNAPSHOT} true to save a snapshot of the screen as well (in -snapshot_directory)
--   {OUT}      where the 2 KB of CPU RAM ($0000-$07FF, read through the CPU's program space) go
--
-- The NES's RAM is plain memory to the CPU's program space, so reading it has no side effects.

local screen = manager.machine.screens[":screen"]
sub = emu.add_machine_frame_notifier(function()
    if screen:frame_number() < {FRAMES} then
        return
    end
    local mem = manager.machine.devices[":maincpu"].spaces["program"]
    local f = assert(io.open("{OUT}", "wb"))
    for a = 0, 0x7FF do
        f:write(string.char(mem:read_u8(a)))
    end
    f:close()
    if {SNAPSHOT} then
        manager.machine.video:snapshot()
    end
    manager.machine:exit()
end)
