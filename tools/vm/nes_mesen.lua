-- tools/vm/compare.py --target nes --ref mesen: Mesen2's half. Run with `mesen --testRunner this.lua
-- ROM.nes` (the image's wrapper around Mesen2's test runner, tools/docker/mesen), after compare.py has
-- replaced the {PLACEHOLDERS}:
--
--   {FRAMES}   how many frames to run: the script stops at the end of the frame whose number (Mesen's
--              frame count, from 0 at power-on) reaches it
--   {OUT}      where the 2 KB of CPU RAM ($0000-$07FF, Mesen's nesInternalRam) go
--   {PICTURE}  where the last frame goes as a binary PPM ("" for none)
--
-- Writing files needs the script window's "allow I/O" setting, which the wrapper's settings.json
-- turns on. The exit code is 0 once the files are written.

emu.addEventCallback(function()
    if emu.getState().frameCount < {FRAMES} then
        return
    end
    local f = assert(io.open("{OUT}", "wb"))
    for a = 0, 0x7FF do
        f:write(string.char(emu.read(a, emu.memType.nesInternalRam)))
    end
    f:close()
    if "{PICTURE}" ~= "" then
        local size = emu.getScreenSize()
        local pixels = emu.getScreenBuffer()
        local p = assert(io.open("{PICTURE}", "wb"))
        p:write(string.format("P6\n%d %d\n255\n", size.width, size.height))
        local row = {}
        for i = 1, size.width * size.height do
            local c = pixels[i]
            row[#row + 1] = string.char((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF)
            if #row == size.width then
                p:write(table.concat(row))
                row = {}
            end
        end
        p:close()
    end
    emu.stop(0)
end, emu.eventType.endFrame)
