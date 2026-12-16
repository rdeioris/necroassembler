-- tools/vm/compare.py --target amiga: FS-UAE 3.1.66's half, its `uae_lua` script, after
-- compare.py has replaced {FRAMES}, the vertical blanks to run.
--
-- This Lua state has no standard libraries (no string, io or os): chip RAM goes out through
-- uae_log, as lines "CHIP <address> <64 bytes>" in decimal, which compare.py reads from FS-UAE's
-- stdout (--stdout). The script can't quit FS-UAE: compare.py kills it once it sees the line
-- "NECRO DONE", after taking a screenshot (F12+S) for --picture, which FS-UAE saves at the next
-- frame it draws.

local frames = 0

function on_uae_vsync()
    frames = frames + 1
    if frames ~= {FRAMES} then
        return
    end
    for base = 0, 524287, 64 do
        local line = "CHIP " .. base
        for i = 0, 63 do
            line = line .. " " .. uae_read_u8(base + i)
        end
        uae_log(line .. "\n")
    end
    uae_log("NECRO DONE\n")
end
