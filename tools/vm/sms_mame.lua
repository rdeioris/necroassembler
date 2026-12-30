-- tools/vm/compare.py --target sms: MAME's half. Run with `mame DRIVER -bios BIOS -cart ROM -debug
-- -debugger none -autoboot_script` this file, after compare.py has replaced the {PLACEHOLDERS}:
--
--   {TRACE}    the trace file: MAME logs each instruction the Z80 runs from the cartridge's first
--              on ("PPPP: disassembly"), with the Z80's cycle count before it ("%d " from tracelog)
--   {SECONDS}  how long to run from the cartridge's first instruction, in seconds of emulated time
--   {SNAPSHOT} true to save a snapshot of the screen as well (in -snapshot_directory)
--   {OUT}      the directory the results go to: ram.bin ($C000-$DFFF), vram.bin (16 KB),
--              cram.bin (32 bytes on the Master System, 64 on the Game Gear), vdpregs.bin (the
--              VDP's registers 0-10 at the end) and start.txt (the registers at the start)
--   {CRAM}     CRAM's size in bytes
--   {INPUTS}   buttons to press: a table of {frame, port tag, field name, value}, frame counted from
--              the cartridge's first instruction in frames of {FRAME_SECONDS} seconds; frame 0's
--              are set before the machine starts (they are held through the BIOS)
--
-- MAME runs its Master System and Game Gear drivers with the stand-in BIOS
-- (tests/emulator/support/sms_bios.s), which starts at $0000 as the cartridge does and hands over
-- through its trampoline in RAM, `OUT ($3E),A` at $DFF0 and `RET` at $DFF2. The trace starts in
-- the action of a breakpoint on that RET: MAME logs an instruction before checking its
-- breakpoints, so the RET itself isn't in it and its first entry is the cartridge's $0000. A read
-- tap sees the RET's fetch (SP $DFEE, the opcode $C9), and another the next fetch from $0000, the
-- cartridge's first: the time and the registers there are noted (start.txt), so the run lasts
-- {SECONDS} from it, at a frame's end.
--
-- The VDP (":sms_vdp") has an address space for VRAM, read directly; CRAM and the registers come
-- from its save state items, found by name (device.items: "0/m_CRAM", "0/m_reg").

local dbg = manager.machine.debugger
local cpu = manager.machine.devices[":maincpu"]
local vdp = manager.machine.devices[":sms_vdp"]
dbg:command('bpset DFF2,1,{trace {TRACE},0,noloop,{tracelog "%d ",totalcycles};bpclear;g}')
dbg:command('g')

local function item(dev, name)
    local index = dev.items[name]
    assert(index, "no save item " .. name)
    return emu.item(index)
end

local start, handed = nil, false
local names = {"PC", "SP", "AF", "BC", "DE", "HL", "IX", "IY", "AF2", "BC2", "DE2", "HL2", "I", "R", "IM",
               "IFF1", "IFF2"}
-- the trampoline's RET, then the cartridge's first instruction
ret_tap = cpu.spaces["program"]:install_read_tap(0xDFF2, 0xDFF2, "ret", function(offset, data, mask)
    if data == 0xC9 and cpu.state["SP"].value == 0xDFEE then
        handed = true
    end
end)
entry_tap = cpu.spaces["program"]:install_read_tap(0, 0, "entry", function(offset, data, mask)
    if start ~= nil or not handed then
        return
    end
    start = manager.machine.time:as_double()
    local f = assert(io.open("{OUT}/start.txt", "w"))
    for _, n in ipairs(names) do
        f:write(string.format("%s=%X\n", n, cpu.state[n].value))
    end
    local regs = item(vdp, "0/m_reg")
    for k = 0, 10 do
        f:write(string.format("VDP%d=%X\n", k, regs:read(k)))
    end
    f:close()
end)

local inputs = {INPUTS}
local function press(frame)
    for _, e in ipairs(inputs) do
        if e[1] == frame then
            local port = assert(manager.machine.ioport.ports[e[2]], "no input port " .. e[2])
            assert(port.fields[e[3]], "no input " .. e[3] .. " in " .. e[2]):set_value(e[4])
        end
    end
end
press(0)
local pressed = 0

local function dump(path, first, last, read)
    local f = assert(io.open(path, "wb"))
    for a = first, last do
        f:write(string.char(read(a)))
    end
    f:close()
end

sub = emu.add_machine_frame_notifier(function()
    if start == nil then
        return
    end
    local now = manager.machine.time:as_double() - start
    while pressed < math.floor(now / {FRAME_SECONDS} + 0.5) do
        pressed = pressed + 1
        press(pressed)
    end
    if now < {SECONDS} then
        return
    end
    dbg:command('trace off')
    local mem = cpu.spaces["program"]
    dump("{OUT}/ram.bin", 0xC000, 0xDFFF, function(a) return mem:read_u8(a) end)
    local vram = vdp.spaces["videoram"]
    dump("{OUT}/vram.bin", 0, 0x3FFF, function(a) return vram:read_u8(a) end)
    local cram = item(vdp, "0/m_CRAM")
    dump("{OUT}/cram.bin", 0, {CRAM} - 1, function(a) return cram:read(a) end)
    local regs = item(vdp, "0/m_reg")
    dump("{OUT}/vdpregs.bin", 0, 10, function(a) return regs:read(a) end)
    if {SNAPSHOT} then
        manager.machine.video:snapshot()
    end
    manager.machine:exit()
end)
