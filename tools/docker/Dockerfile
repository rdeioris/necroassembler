# Reference assemblers and emulators used by necroassembler conformance and integration tests.
#
#   docker build -t necro-tools tools/docker
#
# Dolphin keeps the emulated memory in /dev/shm: run the emulator tests and recordings with
# --shm-size=1g. Recording Dolphin needs Xvfb (it only draws into a window) and ffmpeg.

FROM debian:trixie-slim AS rgbds
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      git ca-certificates build-essential cmake bison pkg-config libpng-dev \
    && rm -rf /var/lib/apt/lists/*
RUN git clone --depth 1 --branch v1.0.4 https://github.com/gbdev/rgbds.git /src/rgbds \
    && cmake -S /src/rgbds -B /src/build -DCMAKE_BUILD_TYPE=Release \
    && cmake --build /src/build -j"$(nproc)" \
    && cmake --install /src/build --prefix /opt/rgbds

FROM debian:trixie-slim
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      cc65 binutils-z80 binutils-m68k-linux-gnu binutils-mips-linux-gnu \
      binutils-powerpc-linux-gnu binutils-arm-none-eabi llvm \
      mame fs-uae mednafen mgba-sdl dolphin-emu xvfb xauth ffmpeg python3 ca-certificates libpng16-16t64 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=rgbds /opt/rgbds /usr/local
ENV PATH="/usr/games:${PATH}"
WORKDIR /work
