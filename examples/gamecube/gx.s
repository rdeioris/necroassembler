# GX: a spinning triangle and quad with colours blended between their corners, drawn by the GPU.
# The CPU sends the GPU (Flipper's "GX" pipeline) its commands through the write-gather pipe:
# vertex formats for the command processor, matrices and a perspective projection for the
# transform unit, rasterizer and pixel engine settings. Every frame it loads a new matrix
# before each shape, sends the vertices, and has the GPU copy its picture from the embedded
# frame buffer (EFB) to a frame buffer in RAM (XFB) that the video interface then shows.
#
#   necro -t gamecube -o gx.dol examples/gamecube/gx.s

XFB0            = 0x00800000    # two frame buffers (physical), 640x480 YUV: the GPU draws
XFB1            = 0x00900000    # into one while the video interface shows the other
FIFO            = 0x00b00000    # the GPU's command FIFO in RAM
FIFO_SIZE       = 0x40000
HW              = 0xcc000000    # hardware registers
PE_TOKEN        = 0x100e        # pixel engine: the last token the GPU reached

# A GPU command loading a BP register (rasterizer, texture, pixel engine): 8-bit register
# number and 24-bit value. BP stands for "blitting processor".
.macro bp reg, value
        .byte   0x61, reg, (value) >> 16, ((value) >> 8) & 0xff, (value) & 0xff
.endmacro

# A command loading a CP register: the command processor's vertex formats.
.macro cp reg, value
        .byte   0x08, reg
        .long   value
.endmacro

# A command loading `count` registers or matrix words of the transform unit (XF) from
# `addr` on; the 32-bit values follow it.
.macro xf addr, count
        .byte   0x10
        .long   (((count) - 1) << 16) | (addr)
.endmacro

# registers of the main loop:
#   r26  HW        r28  angle of the triangle (8.8 bits: 256 = a whole turn)
#   r27  frame     r29  angle of the quad      r31  the write-gather pipe

start:  mfmsr   r3
        rlwinm  r3, r3, 0, 17, 15       # MSR[EE] off: no interrupts, everything is polled
        ori     r3, r3, 0x2000          # MSR[FP] on: the matrices are computed in floats
        mtmsr   r3
        isync
        mfspr   r3, HID2
        oris    r3, r3, 0xe000          # quantized loads, write gathering, paired singles
        mtspr   HID2, r3
        lis     r3, 0x0c07              # GQR2: loads signed 16-bit integers divided by 4096
        mtspr   GQR2, r3
        lis     r3, 0x0c00              # the write-gather pipe collects stores to 0x0C008000
        ori     r3, r3, 0x8000
        mtspr   WPAR, r3
        isync
        lis     r1, 0x8070              # a stack below the frame buffers
        stwu    r1, -32(r1)
        lis     r26, HW@h
        lis     r31, GX_FIFO@h
        ori     r31, r31, GX_FIFO@l
        li      r0, 0
        stw     r0, 0x3004(r26)         # PI_INTMR: no interrupts

        # video interface: 640x480 interlaced NTSC, showing XFB0
        lis     r5, vi_setup@ha
        addi    r5, r5, vi_setup@l
        addi    r6, r26, 0x2000
        li      r7, 0
vi_copy:
        lwzx    r8, r5, r7
        stwx    r8, r6, r7
        addi    r7, r7, 4
        cmpwi   r7, vi_setup_end - vi_setup
        blt     vi_copy

        # The FIFO: the processor interface writes the pipe's 32-byte bursts from PI_FIFO_BASE
        # on, and the command processor reads them from the same buffer. With CP control bit
        # 4 the two are linked: the CP sees how far the CPU has written.
        li      r0, 0
        sth     r0, 2(r26)              # CP control: stopped while it is set up
        lis     r5, cp_fifo@ha
        addi    r5, r5, cp_fifo@l
cp_regs:
        lhz     r6, 0(r5)               # register offset, value; offset 0 ends
        lhz     r7, 2(r5)
        addi    r5, r5, 4
        sthx    r7, r26, r6
        cmpwi   r6, 0
        bne     cp_regs
        lis     r3, FIFO@h
        stw     r3, 0x300c(r26)         # PI_FIFO_BASE, PI_FIFO_END and the write pointer
        lis     r4, (FIFO + FIFO_SIZE - 4)@h
        ori     r4, r4, (FIFO + FIFO_SIZE - 4)@l
        stw     r4, 0x3010(r26)
        stw     r3, 0x3014(r26)
        li      r0, 0x11                # CP control: read the FIFO, linked to the CPU
        sth     r0, 2(r26)

        lis     r4, gx_setup@ha         # the settings that never change
        addi    r4, r4, gx_setup@l
        li      r5, gx_setup_end - gx_setup
        bl      gp_copy
        bl      gp_flush

        li      r27, 1                  # frame 1: the token register starts at 0
        li      r28, 0
        li      r29, 0

frame:  addi    r28, r28, 0x200         # the angles turn at different speeds
        addi    r29, r29, 0x140

        # the background: a quad with its own matrix 3, which never changes
        lis     r4, background@ha
        addi    r4, r4, background@l
        li      r5, background_end - background
        bl      gp_copy

        # the triangle, turning around the vertical axis, on the left
        #   cos a   0   sin a   -130
        #   0       1   0       0
        #  -sin a   0   cos a   -450
        mr      r3, r28
        bl      sincos                  # f1 = sin, f2 = cos
        lis     r5, consts@ha
        addi    r5, r5, consts@l
        lfs     f0, 0(r5)               # 0
        lfs     f3, 4(r5)               # 1
        lfs     f4, 8(r5)               # -130
        lfs     f5, 12(r5)              # -450
        fneg    f6, f1
        bl      matrix_header
        stfs    f2, 0(r31)
        stfs    f0, 0(r31)
        stfs    f1, 0(r31)
        stfs    f4, 0(r31)
        stfs    f0, 0(r31)
        stfs    f3, 0(r31)
        stfs    f0, 0(r31)
        stfs    f0, 0(r31)
        stfs    f6, 0(r31)
        stfs    f0, 0(r31)
        stfs    f2, 0(r31)
        stfs    f5, 0(r31)
        lis     r4, triangle@ha
        addi    r4, r4, triangle@l
        li      r5, triangle_end - triangle
        bl      gp_copy

        # the quad, turning around the horizontal axis, on the right. The GPU reads the
        # commands in order, so the triangle above was drawn with the matrix loaded before it.
        #   1   0       0       130
        #   0   cos b  -sin b   0
        #   0   sin b   cos b   -450
        mr      r3, r29
        bl      sincos
        fneg    f4, f4                  # 130
        fneg    f6, f1
        bl      matrix_header
        stfs    f3, 0(r31)
        stfs    f0, 0(r31)
        stfs    f0, 0(r31)
        stfs    f4, 0(r31)
        stfs    f0, 0(r31)
        stfs    f2, 0(r31)
        stfs    f6, 0(r31)
        stfs    f0, 0(r31)
        stfs    f0, 0(r31)
        stfs    f1, 0(r31)
        stfs    f2, 0(r31)
        stfs    f5, 0(r31)
        lis     r4, quad@ha
        addi    r4, r4, quad@l
        li      r5, quad_end - quad
        bl      gp_copy

        # Copy the EFB to the frame buffer that is not on screen, clearing the EFB for the
        # next frame, then a token with the frame number: the pixel engine stores it in
        # PE_TOKEN when the GPU gets there, after the copy.
        rlwinm  r4, r27, 15, 16, 16     # (frame & 1) * 0x8000: XFB1 >> 5 - XFB0 >> 5
        lis     r3, 0x4b00 | (XFB0 >> 21)
        or      r3, r3, r4
        bl      gp_bp                   # BP 0x4B: the copy's destination >> 5
        lis     r3, 0x5200
        ori     r3, r3, 0x4803
        bl      gp_bp                   # BP 0x52: copy to an XFB, clear, clamp
        clrlwi  r4, r27, 16
        lis     r3, 0x4700
        or      r3, r3, r4
        bl      gp_bp                   # BP 0x47: the token
        bl      gp_flush
wait_gpu:
        lhz     r3, PE_TOKEN(r26)
        clrlwi  r4, r27, 16
        cmpw    r3, r4
        bne     wait_gpu

        # Wait for the next field: the display interrupts DI0 (half-way down the frame) and DI1
        # (at its top) each come once a frame; their bit 31 says they have happened, even
        # with interrupts off. Clear both, then wait for one.
        lwz     r3, 0x2030(r26)
        clrlwi  r3, r3, 1
        stw     r3, 0x2030(r26)
        lwz     r3, 0x2034(r26)
        clrlwi  r3, r3, 1
        stw     r3, 0x2034(r26)
wait_field:
        lwz     r3, 0x2030(r26)
        lwz     r4, 0x2034(r26)
        or      r3, r3, r4
        andis.  r3, r3, 0x8000
        beq     wait_field

        # show the new picture: even lines from VI_TFBL, the odd ones a line later
        rlwinm  r4, r27, 15, 16, 16
        lis     r3, 0x1000 | (XFB0 >> 21)
        or      r3, r3, r4
        stw     r3, 0x201c(r26)
        addi    r3, r3, 1280 >> 5
        stw     r3, 0x2024(r26)
        addi    r27, r27, 1
        b       frame

# Sine and cosine of the angle r3 (256 = a turn, in 8.8 bits) as floats in f1 and f2: the
# table holds sin * 4096 as 16-bit integers, which psq_l with GQR2 loads as floats.
sincos: lis     r5, sine@ha
        addi    r5, r5, sine@l
        rlwinm  r6, r3, 25, 23, 30      # (angle >> 8 & 255) * 2: offset in the table
        psq_lx  f1, r5, r6, 1, 2        # W = 1: one value
        addi    r6, r6, 128             # a quarter of a turn on: the cosine
        andi.   r6, r6, 510
        psq_lx  f2, r5, r6, 1, 2
        blr

# Starts loading position matrix 0: XF addresses 0 to 11, three rows of four floats.
matrix_header:
        li      r0, 0x10
        stb     r0, 0(r31)
        lis     r0, 11                  # 12 values from address 0
        stw     r0, 0(r31)
        blr

# Writes the r5 bytes at r4 to the write-gather pipe.
gp_copy:
        mtctr   r5
1:      lbz     r0, 0(r4)
        addi    r4, r4, 1
        stb     r0, 0(r31)
        bdnz    1b
        blr

# Loads a BP register: number and value in r3.
gp_bp:  li      r0, 0x61
        stb     r0, 0(r31)
        stw     r3, 0(r31)
        blr

# Pushes what is still in the write-gather pipe to the FIFO, with 32 bytes of NOPs.
gp_flush:
        li      r0, 0
        li      r3, 8
        mtctr   r3
1:      stw     r0, 0(r31)
        bdnz    1b
        blr

# ---------------------------------------------------------------------------------- data

        .align  2
consts: .float  0, 1, -130, -450

# Video interface registers from 0xCC002000: 640x480 interlaced NTSC timing, the frame
# buffer (the even lines at XFB0, the odd ones a line of 1280 bytes later), the display
# interrupts DI0 and DI1, 640 pixels a line with a stride of two lines, no scaling, filters.
vi_setup:
        .long   0x0f060001, 0x476901ad, 0x02ea5140, 0x00030018
        .long   0x00020019, 0x410c410c, 0x40ed40ed
        .long   0x10000000 | (XFB0 >> 5), 0
        .long   0x10000000 | ((XFB0 + 1280) >> 5), 0
        .long   0, 0x110701ae, 0x10010001, 0x00010001, 0x00010001
        .long   0, 0, 0x28500100, 0x1ae771f0, 0x0db4a574, 0x00c1188e
        .long   0xc4c0cbe2, 0xfcecdecf, 0x13130f08, 0x00080c0f
        .long   0x00ff0000, 0, 0x02800000, 0x000000ff, 0x00ff00ff, 0x00ff00ff
vi_setup_end:

# Command processor registers (offset from HW, 16-bit value) for the FIFO, ending at 0:
# base, end, the high and low watermarks, the distance between read and write pointers
# (nothing in it yet), the write and read pointers.
cp_fifo:
        .half   0x20, FIFO & 0xffff, 0x22, FIFO >> 16
        .half   0x24, (FIFO + FIFO_SIZE - 4) & 0xffff, 0x26, (FIFO + FIFO_SIZE - 4) >> 16
        .half   0x28, (FIFO_SIZE - 0x4000) & 0xffff, 0x2a, (FIFO_SIZE - 0x4000) >> 16
        .half   0x2c, (FIFO_SIZE / 2) & 0xffff, 0x2e, (FIFO_SIZE / 2) >> 16
        .half   0x30, 0, 0x32, 0
        .half   0x34, FIFO & 0xffff, 0x36, FIFO >> 16
        .half   0x38, FIFO & 0xffff, 0x3a, FIFO >> 16
        .half   0, 0

# The GPU set up once.
gx_setup:
        # vertices: x, y, z as 16-bit integers and an RGBA colour, sent directly in the FIFO
        cp      0x50, 0x00002200        # VCD_LO: position and colour 0, direct
        cp      0x60, 0                 # VCD_HI: no texture coordinates
        cp      0x70, 0x40016007        # VAT_A, format 0: xyz s16, colour RGBA8888
        cp      0x80, 0x80000000        # VAT_B
        cp      0x90, 0                 # VAT_C
        cp      0x30, 0                 # matrix index: position matrix 0
        cp      0x40, 0
        xf      0x1008, 1               # the vertices carry a colour
        .long   1
        xf      0x1009, 1               # one colour channel
        .long   1
        xf      0x100e, 1               # colour 0: from the vertex, no lighting
        .long   1
        xf      0x1010, 1               # alpha 0: likewise
        .long   1
        xf      0x1018, 2               # matrix index, as in the CP
        .long   0, 0
        xf      0x103f, 1               # no texture coordinates
        .long   0
        # viewport: scale and offset of x, y and z (the GPU's coordinates start at 342)
        xf      0x101a, 6
        .float  320, -240, 16777215, 342 + 320, 342 + 240, 16777215
        # perspective projection: x and y scaled by 1.25 and 1.667, near 100, far 1000
        xf      0x1020, 7
        .float  1.25, 0, 1.6667, 0, -0.11111, -111.111
        .long   0
        # position matrix 3 (XF address 12: each matrix index counts 4 words, a 3x4 matrix
        # takes 12): the background at z = -900, unmoved
        xf      12, 12
        .float  1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, -900

        bp      0x00, 0x000010          # GEN_MODE: one colour channel, one TEV stage,
                                        # no culling: both sides of a shape are drawn
        bp      0x01, 0x666666          # sample positions: the pixel centre
        bp      0x02, 0x666666
        bp      0x03, 0x666666
        bp      0x04, 0x666666
        bp      0x20, 0x156156          # scissor: 342,342
        bp      0x21, 0x3d5335          #       to 981,821
        bp      0x59, 0x02acab          # scissor offset: 342/2, 342/2
        bp      0x28, 0x3bf03f          # TEV stage 0 takes colour 0, no texture
        bp      0xc0, 0x08fffa          # TEV colour: the rasterized colour, clamped
        bp      0xc1, 0x08ffd0          # TEV alpha: likewise
        bp      0xf6, 0x000004          # swap table 0: r, g
        bp      0xf7, 0x00000e          #               b, a
        bp      0xf3, 0x3f0000          # alpha test: always passes
        bp      0x40, 0x000017          # depth: test (less or equal) and update
        bp      0x41, 0x000018          # colour and alpha updates, no blending
        bp      0x42, 0
        bp      0x43, 0x000040          # RGB8 and 24-bit Z, depth test before texturing
        bp      0x49, 0                 # copies: from 0,0
        bp      0x4a, 0x077e7f          #         640x480
        bp      0x4d, 1280 >> 5         # to a frame buffer of 1280-byte lines
        bp      0x4e, 0x000100          #         unscaled
        bp      0x4f, 0x00ff00          # cleared to black (alpha, red)
        bp      0x50, 0                 #                  (green, blue)
        bp      0x51, 0xffffff          # and to the far depth
        bp      0x53, 0x595000          # vertical filter: 0, 0, 21, 22
        bp      0x54, 0x000015          #                  21, 0, 0
gx_setup_end:

# Draw commands: opcode 0x80 draws quads, 0x90 triangles, 0x98 a triangle strip, with
# vertex format 0 in the low 3 bits, then the number of vertices and the vertices.
background:
        cp      0x30, 3                 # matrix 3, for the CP and the XF
        xf      0x1018, 1
        .long   3
        .byte   0x80                    # one quad
        .half   4
        .half   -1000, 750, 0           # x, y, z, then the colour RGBA
        .long   0x203070ff
        .half   1000, 750, 0
        .long   0x502060ff
        .half   1000, -750, 0
        .long   0x100818ff
        .half   -1000, -750, 0
        .long   0x081830ff
        cp      0x30, 0                 # back to matrix 0 for what follows
        xf      0x1018, 1
        .long   0
background_end:

triangle:
        .byte   0x90                    # one triangle
        .half   3
        .half   0, 110, 0
        .long   0xff4040ff              # red
        .half   100, -70, 0
        .long   0x40ff40ff              # green
        .half   -100, -70, 0
        .long   0x4060ffff              # blue
triangle_end:

quad:   .byte   0x80
        .half   4
        .half   -90, 90, 0
        .long   0xffe040ff              # yellow
        .half   90, 90, 0
        .long   0xff40c0ff              # pink
        .half   90, -90, 0
        .long   0x40e0ffff              # cyan
        .half   -90, -90, 0
        .long   0xffffffff              # white
quad_end:

        .align  1
# sin(n * 2 pi / 256) * 4096
sine:
        .half   0, 101, 201, 301, 401, 501, 601, 700, 799, 897, 995, 1092, 1189, 1285, 1380, 1474
        .half   1567, 1660, 1751, 1842, 1931, 2019, 2106, 2191, 2276, 2359, 2440, 2520, 2598, 2675, 2751, 2824
        .half   2896, 2967, 3035, 3102, 3166, 3229, 3290, 3349, 3406, 3461, 3513, 3564, 3612, 3659, 3703, 3745
        .half   3784, 3822, 3857, 3889, 3920, 3948, 3973, 3996, 4017, 4036, 4052, 4065, 4076, 4085, 4091, 4095
        .half   4096, 4095, 4091, 4085, 4076, 4065, 4052, 4036, 4017, 3996, 3973, 3948, 3920, 3889, 3857, 3822
        .half   3784, 3745, 3703, 3659, 3612, 3564, 3513, 3461, 3406, 3349, 3290, 3229, 3166, 3102, 3035, 2967
        .half   2896, 2824, 2751, 2675, 2598, 2520, 2440, 2359, 2276, 2191, 2106, 2019, 1931, 1842, 1751, 1660
        .half   1567, 1474, 1380, 1285, 1189, 1092, 995, 897, 799, 700, 601, 501, 401, 301, 201, 101
        .half   0, -101, -201, -301, -401, -501, -601, -700, -799, -897, -995, -1092, -1189, -1285, -1380, -1474
        .half   -1567, -1660, -1751, -1842, -1931, -2019, -2106, -2191, -2276, -2359, -2440, -2520, -2598, -2675, -2751, -2824
        .half   -2896, -2967, -3035, -3102, -3166, -3229, -3290, -3349, -3406, -3461, -3513, -3564, -3612, -3659, -3703, -3745
        .half   -3784, -3822, -3857, -3889, -3920, -3948, -3973, -3996, -4017, -4036, -4052, -4065, -4076, -4085, -4091, -4095
        .half   -4096, -4095, -4091, -4085, -4076, -4065, -4052, -4036, -4017, -3996, -3973, -3948, -3920, -3889, -3857, -3822
        .half   -3784, -3745, -3703, -3659, -3612, -3564, -3513, -3461, -3406, -3349, -3290, -3229, -3166, -3102, -3035, -2967
        .half   -2896, -2824, -2751, -2675, -2598, -2520, -2440, -2359, -2276, -2191, -2106, -2019, -1931, -1842, -1751, -1660
        .half   -1567, -1474, -1380, -1285, -1189, -1092, -995, -897, -799, -700, -601, -501, -401, -301, -201, -101
