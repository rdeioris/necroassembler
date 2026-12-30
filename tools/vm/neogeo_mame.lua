-- tools/vm/compare_neogeo.py: MAME's half. Run with `mame aes|neogeo ... necro -debug -debugger none
-- -autoboot_script` this file, after compare_neogeo.py has replaced the {PLACEHOLDERS}:
--
--   {TRACE}     the 68000's trace, each instruction from reset on with totalcycles before it
--   {Z80TRACE}  the Z80's, or empty for none
--   {FRAMES}    how many frames to run
--   {OUT}       where ram.bin, backup.bin (MVS), card.bin, vram.bin, palette.bin and z80.bin go
--   {SNAPSHOT}  true to save a snapshot of the last frame
--   {INPUTS}    buttons to press: a table of {frame, port tag, field name, value}
--
-- VRAM and the palettes are read from save state items: words, written here high byte first.

local machine = manager.machine
local dbg = machine.debugger
local cpu = machine.devices[":maincpu"]
dbg:command('trace {TRACE},:maincpu,noloop,{tracelog "%d ",totalcycles}')
if "{Z80TRACE}" ~= "" then
    dbg:command('trace {Z80TRACE},:audiocpu,noloop,{tracelog "%d ",totalcycles}')
end
dbg:command('g')

local inputs = {INPUTS}
local function press(frame)
    for _, e in ipairs(inputs) do
        if e[1] == frame then
            local port = assert(machine.ioport.ports[e[2]], "no input port " .. e[2])
            assert(port.fields[e[3]], "no input " .. e[3] .. " in " .. e[2]):set_value(e[4])
        end
    end
end
press(0)

local function words(path, tag, name)
    local index = assert(machine.devices[tag].items[name], "no save item " .. name)
    local item = emu.item(index)
    local f = assert(io.open(path, "wb"))
    for k = 0, item.count - 1 do
        f:write(string.pack(">I2", item:read(k)))
    end
    f:close()
end
local function bytes(path, space, first, last)
    local f = assert(io.open(path, "wb"))
    for a = first, last do
        f:write(string.char(space:read_u8(a)))
    end
    f:close()
end

local frame = 0
sub = emu.add_machine_frame_notifier(function()
    frame = frame + 1
    press(frame)
    if frame < {FRAMES} then
        return
    end
    dbg:command('trace off,:maincpu')
    if "{Z80TRACE}" ~= "" then
        dbg:command('trace off,:audiocpu')
    end
    local mem = cpu.spaces["program"]
    bytes("{OUT}/ram.bin", mem, 0x100000, 0x10FFFF)
    if machine.system.name ~= "aes" then
        bytes("{OUT}/backup.bin", mem, 0xD00000, 0xD0FFFF)
    end
    bytes("{OUT}/z80.bin", machine.devices[":audiocpu"].spaces["program"], 0xF800, 0xFFFF)
    local card = machine.devices[":memcard"].items["0/m_memcard_data"]
    if card then
        local item = emu.item(card)
        local f = assert(io.open("{OUT}/card.bin", "wb"))
        for k = 0, item.count - 1 do
            f:write(string.char(item:read(k)))
        end
        f:close()
    end
    words("{OUT}/vram.bin", ":spritegen", "0/m_videoram")
    words("{OUT}/palette.bin", ":", "0/m_paletteram")
    if {SNAPSHOT} then
        machine.video:snapshot()
    end
    machine:exit()
end)
