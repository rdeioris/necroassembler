-- tools/vm/compare.py --target genesis: MAME's half. Run with `mame genesis -cart ROM -debug
-- -debugger none -autoboot_script` this file, after compare.py has replaced the {PLACEHOLDERS}:
--
--   {ENTRY}   the reset PC (hex): the trace starts there, and MAME logs each instruction it runs,
--             with the 68000's cycle count before it ("%d " from tracelog), to {TRACE}
--   {CYCLES}  how many 68000 clocks to run; {CLOCK} the 68000's clock in Hz
--   {SNAPSHOT} true to save a snapshot of the screen as well (in -snapshot_directory)
--   {OUT}     the directory the memories go to: ram.bin (the program space's FF0000-FFFFFF),
--             vram.bin, cram.bin and vsram.bin, all bytes in address order
--
-- The VDP (":gen_vdp", a sega315_5313) has an address space only for VRAM, and that one reads
-- back nothing useful from Lua; its memories are read through MAME's save state items, which
-- MAME 0.276 lists without names. The items are found by index, checked by size: VRAM is item
-- 134 (32768 words), CRAM item 80 and VSRAM item 137 (64 words each; VSRAM's last 24 are not
-- the Mega Drive's and are dropped). The indices were found with a script that listed every
-- item's size and contents and matched them against necro-vm's memories (sprites.s, vdp_ports.s).

local VRAM_ITEM, CRAM_ITEM, VSRAM_ITEM = 134, 80, 137

local function dump_item(path, index, words, keep)
    local it = emu.item(index)
    assert(it.size == 2 and it.count == words,
        string.format("save item %d is %d x %d bytes, not %d words", index, it.count, it.size, words))
    local f = assert(io.open(path, "wb"))
    for k = 0, keep - 1 do
        f:write(string.pack(">I2", it:read(k)))
    end
    f:close()
end

local dbg = manager.machine.debugger
dbg:command('bpset {ENTRY},1,{trace {TRACE},0,noloop,{tracelog "%d ",totalcycles};bpclear;g}')
dbg:command('g')
sub = emu.add_machine_frame_notifier(function()
    if manager.machine.time:as_double() * {CLOCK} < {CYCLES} then
        return
    end
    dbg:command('trace off')
    local mem = manager.machine.devices[":maincpu"].spaces["program"]
    local f = assert(io.open("{OUT}/ram.bin", "wb"))
    for a = 0xFF0000, 0xFFFFFE, 2 do
        f:write(string.pack(">I2", mem:read_u16(a)))
    end
    f:close()
    dump_item("{OUT}/vram.bin", VRAM_ITEM, 32768, 32768)
    dump_item("{OUT}/cram.bin", CRAM_ITEM, 64, 64)
    dump_item("{OUT}/vsram.bin", VSRAM_ITEM, 64, 40)
    if {SNAPSHOT} then
        manager.machine.video:snapshot()
    end
    manager.machine:exit()
end)
