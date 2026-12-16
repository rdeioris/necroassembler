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

FROM debian:trixie-slim
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      cc65 binutils-z80 binutils-m68k-linux-gnu binutils-mips-linux-gnu g++-mipsel-linux-gnu make git \
      binutils-powerpc-linux-gnu binutils-arm-none-eabi binutils-sh-elf llvm nasm \
      mame fs-uae mednafen mgba-sdl dolphin-emu dosbox xvfb xauth xdotool ffmpeg python3 ca-certificates libpng16-16t64 \
      libsdl2-2.0-0 libglew2.2 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=rgbds /opt/rgbds /usr/local
COPY --from=wladx /opt/wla /usr/local
# BlastEm 1.0 (GPLv3: its COPYING is next to the binary), the reference for the Mega Drive's timing.
COPY --from=blastem /opt/blastem /opt/blastem
# Mesen2 2.1.1 (GPLv3: its LICENSE is next to the binary), run only as an outside program, and its wrapper.
COPY --from=mesen /opt/mesen /opt/mesen
COPY mesen /usr/local/bin/mesen
RUN sed -i 's/\r$//' /usr/local/bin/mesen && chmod 755 /usr/local/bin/mesen
ENV PATH="/opt/blastem:/usr/games:${PATH}"
WORKDIR /work
