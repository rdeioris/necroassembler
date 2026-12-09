# Reference assemblers and emulators used by necroassembler conformance and integration tests.
#
#   docker build -t necro-tools tools/docker
#
# Dolphin keeps the emulated memory in /dev/shm: run the emulator tests and recordings with
# --shm-size=1g. Recording Dolphin and DOSBox needs Xvfb (they only draw into a window), ffmpeg and
# xdotool (DOSBox starts its sound capture and reads its keys from key presses).
# BlastEm runs under xvfb-run with its debugger (-d) reading commands from stdin (-t; tools/vm/compare.py).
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
ENV PATH="/opt/blastem:/usr/games:${PATH}"
WORKDIR /work
