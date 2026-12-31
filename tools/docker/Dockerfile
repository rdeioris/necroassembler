# Reference assemblers and emulators used by necroassembler conformance and integration tests.
#
#   docker build -t necro-tools tools/docker
#
# Dolphin keeps the emulated memory in /dev/shm: run the emulator tests and recordings with
# --shm-size=1g. Recording Dolphin and DOSBox needs Xvfb (they only draw into a window), ffmpeg and
# xdotool (DOSBox starts its sound capture and reads its keys from key presses).
# BlastEm runs under xvfb-run with its debugger (-d) reading commands from stdin (-t; tools/vm/compare.py).
# Mesen2 runs headless through its test runner: `mesen --testRunner SCRIPT.lua ROM` (the wrapper
# tools/docker/mesen; tools/vm/compare.py --target nes --ref mesen).
# OpenBIOS is built with the MIPS cross compiler (tools/bios/build-openbios.sh).
# The Amiga's references run our stand-in boot ROM (tests/emulator/support/amiga_boot.s), never a
# Kickstart. vAmiga runs a RetroShell script with `VAHeadless <script>` (`regression setup A500_OCS_1MB
# <rom>`, `wait <seconds>`, `mem save bin`, `screenshot save`). FS-UAE runs under Xvfb with
# `uae_lua = <script>` in its config: the script's on_uae_vsync() reads memory with uae_read_u8() and
# writes it with uae_log(); F12+S (xdotool) saves its screenshots.

FROM debian:trixie-slim AS rgbds
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      git ca-certificates build-essential cmake bison pkg-config libpng-dev \
    && rm -rf /var/lib/apt/lists/*
RUN git clone --depth 1 --branch v1.0.4 https://github.com/gbdev/rgbds.git /src/rgbds \
    && cmake -S /src/rgbds -B /src/build -DCMAKE_BUILD_TYPE=Release \
    && cmake --build /src/build -j"$(nproc)" \
    && cmake --install /src/build --prefix /opt/rgbds

FROM debian:trixie-slim AS wladx
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends       git ca-certificates build-essential cmake     && rm -rf /var/lib/apt/lists/*
RUN git clone --depth 1 --branch v10.8 https://github.com/vhelin/wla-dx.git /src/wla-dx     && cmake -S /src/wla-dx -B /src/build -DCMAKE_BUILD_TYPE=Release -DGDB_DEBUGGING=OFF     && cmake --build /src/build -j"$(nproc)" --target wla-65816 wla-spc700 wlalink     && mkdir -p /opt/wla/bin && cp /src/build/binaries/wla-65816 /src/build/binaries/wla-spc700 /src/build/binaries/wlalink /opt/wla/bin/

# BlastEm 1.0 from its Mercurial repository, built with its Makefile against the system's zlib.
FROM debian:trixie-slim AS blastem
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      mercurial ca-certificates build-essential pkg-config python3 libsdl2-dev libglew-dev zlib1g-dev \
    && rm -rf /var/lib/apt/lists/*
RUN hg clone -r v1.0.0 https://www.retrodev.com/repos/blastem /src/blastem \
    && make -C /src/blastem -j"$(nproc)" HOST_ZLIB=1 blastem termhelper \
    && mkdir -p /opt/blastem \
    && cd /src/blastem \
    && cp -r blastem termhelper default.cfg systems.cfg rom.db gamecontrollerdb.txt shaders images \
         COPYING /opt/blastem/

# vAmiga v6.0b2 (tagged 2026-12-07; MPL 2.0, its LICENSE is next to the binary): the headless
# runner of its core, the Amiga's timing reference. Not the v5.1 release (2026-11-25): its runner
# returns at a script's first `wait`, a race v6.0b2 fixes. Pinned to the tag's commit,
# 3572a08cca5e9d322ba0133ec189cf4ad9062dff: a beta tag may move, and the build fails if it has,
# rather than quietly changing the reference the known-difference lists are settled against.
FROM debian:trixie-slim AS vamiga
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      git ca-certificates build-essential cmake zlib1g-dev \
    && rm -rf /var/lib/apt/lists/*
RUN git clone --depth 1 --branch v6.0b2 https://github.com/dirkwhoffmann/vAmiga.git /src/vamiga \
    && test "$(git -C /src/vamiga rev-parse HEAD)" = 3572a08cca5e9d322ba0133ec189cf4ad9062dff \
    && cmake -S /src/vamiga/Core -B /src/build -DCMAKE_BUILD_TYPE=Release \
    && cmake --build /src/build -j"$(nproc)" --target VAHeadless \
    && mkdir -p /opt/vamiga && cp /src/build/VAHeadless /src/vamiga/LICENSE /opt/vamiga/

# FS-UAE 3.1.66 (tagged 2021-12-19, its last stable release; GPLv2) with its Lua scripting, which
# Debian's package leaves out. Two build fixes, no source changes: its C++ files include Lua's
# headers without extern "C" (forced in with -include), and liblua.a must come after libfsemu.a.
# Pinned to the tag's commit, f5bf0271008d6c16eb255475345ee9af1ef3ce7c (checked after the clone).
FROM debian:trixie-slim AS fsuae
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      git ca-certificates build-essential autoconf automake libtool gettext pkg-config zip \
      libsdl2-dev libglib2.0-dev libpng-dev libopenal-dev libfreetype-dev libxi-dev libx11-dev \
      libgl-dev zlib1g-dev libmpeg2-4-dev libsamplerate0-dev \
    && rm -rf /var/lib/apt/lists/*
RUN git clone --depth 1 --branch v3.1.66 https://github.com/FrodeSolheim/fs-uae.git /src/fs-uae \
    && test "$(git -C /src/fs-uae rev-parse HEAD)" = f5bf0271008d6c16eb255475345ee9af1ef3ce7c \
    && printf 'extern "C" {\n#include <lua.h>\n#include <lauxlib.h>\n#include <lualib.h>\n}\n' > /src/lua-c.h \
    && cd /src/fs-uae && ./bootstrap && ./configure --enable-lua \
    && make -j"$(nproc)" liblua.a \
    && libs="$(printf 'print:\n\t@echo $(LIBS)\n' | make -s -f Makefile -f - print)" \
    && make -j"$(nproc)" CXXFLAGS="-g -O2 -include /src/lua-c.h" LIBS="/src/fs-uae/liblua.a $libs" \
    && mkdir -p /opt/fs-uae && cp fs-uae fs-uae.dat COPYING /opt/fs-uae/

# Mesen2 2.1.1 (commit 137ae7ce3bf3f539d007e2c4ef3cb3b6c97672a1), the reference for the NES's timing: its
# C++ core and its .NET 8 front end (whose --testRunner mode needs no display), published as one
# self-contained executable. Its makefile zips the core into the front end; the core is built first.
FROM mcr.microsoft.com/dotnet/sdk:8.0 AS mesen
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      git ca-certificates build-essential libsdl2-dev zip \
    && rm -rf /var/lib/apt/lists/*
RUN git clone --depth 1 --branch 2.1.1 https://github.com/SourMesen/Mesen2.git /src/mesen \
    && test "$(git -C /src/mesen rev-parse HEAD)" = 137ae7ce3bf3f539d007e2c4ef3cb3b6c97672a1 \
    && USE_GCC=true make -C /src/mesen -j"$(nproc)" core
RUN cd /src/mesen \
    && USE_GCC=true make ui PUBLISHFLAGS="-r linux-x64 --self-contained true -p:PublishSingleFile=true" \
    && mkdir -p /opt/mesen && cp bin/linux-x64/Release/linux-x64/publish/Mesen LICENSE /opt/mesen/

# Geolith 0.5.1 (November 2026; BSD-3-Clause, its LICENSE and LICENSES are next to the binary), the Neo Geo's
# second reference: its core, unchanged, with geolith_run.c in place of a frontend. The archive is checked against
# its SHA-256.
FROM debian:trixie-slim AS geolith
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ca-certificates curl gcc libc6-dev \
    && rm -rf /var/lib/apt/lists/*
COPY geolith_run.c /src/geolith_run.c
RUN cd /src \
    && curl -fsSL -o geolith.tar.gz https://gitlab.com/jgemu/geolith/-/archive/0.5.1/geolith-0.5.1.tar.gz \
    && echo "f061db309bfba42a28d4a18951f345acb7034f5b8dea75b1f3cfe8a2d1b30fcc  geolith.tar.gz" | sha256sum -c \
    && tar xzf geolith.tar.gz && cd geolith-0.5.1 && mkdir -p /opt/geolith \
    && gcc -std=gnu11 -O2 -w -DOUTSIDE_SPEEX -DRANDOM_PREFIX=geo -DFLOATING_POINT \
         -Isrc -Ideps -Ideps/dr -Ideps/miniz -o /opt/geolith/geolith_run /src/geolith_run.c \
         src/m68k/m68kcpu.c src/m68k/m68kops.c src/ymfm/*.c src/z80/z80.c $(ls src/geo*.c | grep -v chd) \
         deps/miniz/miniz.c deps/speex/resample.c -lm \
    && cp LICENSE LICENSES /opt/geolith/

FROM debian:trixie-slim
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      cc65 binutils-z80 binutils-m68k-linux-gnu binutils-mips-linux-gnu g++-mipsel-linux-gnu make git \
      binutils-powerpc-linux-gnu binutils-arm-none-eabi binutils-sh-elf llvm nasm \
      mame mednafen mgba-sdl dolphin-emu dosbox xvfb xauth xdotool ffmpeg python3 ca-certificates libpng16-16t64 \
      libsdl2-2.0-0 libglew2.2 libglib2.0-0t64 libopenal1 libfreetype6 libxi6 libx11-6 libgl1 \
      libmpeg2-4 libsamplerate0 zlib1g \
    && rm -rf /var/lib/apt/lists/*
COPY --from=rgbds /opt/rgbds /usr/local
COPY --from=wladx /opt/wla /usr/local
# BlastEm 1.0 (GPLv3: its COPYING is next to the binary), the reference for the Mega Drive's timing.
COPY --from=blastem /opt/blastem /opt/blastem
COPY --from=vamiga /opt/vamiga /opt/vamiga
COPY --from=fsuae /opt/fs-uae /opt/fs-uae
# Mesen2 2.1.1 (GPLv3: its LICENSE is next to the binary), run only as an outside program, and its wrapper.
COPY --from=mesen /opt/mesen /opt/mesen
COPY mesen /usr/local/bin/mesen
RUN sed -i 's/\r$//' /usr/local/bin/mesen && chmod 755 /usr/local/bin/mesen
COPY --from=geolith /opt/geolith /opt/geolith
ENV PATH="/opt/geolith:/opt/blastem:/opt/vamiga:/opt/fs-uae:/usr/games:${PATH}"
WORKDIR /work
