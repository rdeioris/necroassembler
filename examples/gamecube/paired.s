# Paired singles: a spiral galaxy of 400 points turned by the CPU two floats at a time.
# The Gekko's paired-single unit holds two single-precision floats in each FP register and
# works on both at once. A point (x, y) is one register: turning it is two instructions,
# ps_muls0 and ps_madds1 (the columns of the rotation matrix times x, plus times y), and one
# ps_madd scales and centres it. psq_st then converts the pair to 16-bit integers through a
# quantization register (GQR) as it stores it, straight into the GPU's FIFO as the point's
# position. The points are laid out once as a sunflower spiral, again with paired singles.
#
#   necro -t gamecube -o paired.dol examples/gamecube/paired.s

XFB0            = 0x00800000    # two frame buffers (physical), 640x480 YUV
XFB1            = 0x00900000
FIFO            = 0x00b00000    # the GPU's command FIFO
FIFO_SIZE       = 0x40000
FONT_TEX        = 0x00c00000    # the font texture (physical), 8x512 I8
CACHED          = 0x80000000    # RAM through the CPU's data cache
HW              = 0xcc000000
PE_TOKEN        = 0x100e
POINTS          = 400

.macro bp reg, value            # a BP register (rasterizer, textures, pixel engine)
        .byte   0x61, reg, (value) >> 16, ((value) >> 8) & 0xff, (value) & 0xff
.endmacro
.macro cp reg, value            # a CP register (vertex formats)
        .byte   0x08, reg
        .long   value
.endmacro
.macro xf addr, count           # transform unit registers or matrices; the values follow
        .byte   0x10
        .long   (((count) - 1) << 16) | (addr)
.endmacro

start:  mfmsr   r3
        rlwinm  r3, r3, 0, 17, 15       # MSR[EE] off: no interrupts
        ori     r3, r3, 0x2000          # MSR[FP] on
        mtmsr   r3
        isync
        mfspr   r3, HID2
        oris    r3, r3, 0xe000          # quantized loads, write gathering, paired singles
        mtspr   HID2, r3
        lis     r3, 0x0c00              # the write-gather pipe collects stores to 0x0C008000
        ori     r3, r3, 0x8000
        mtspr   WPAR, r3
        isync
        lis     r1, 0x8070
        stwu    r1, -32(r1)
        lis     r26, HW@h
        lis     r31, GX_FIFO@h
        ori     r31, r31, GX_FIFO@l
        li      r0, 0
        stw     r0, 0x3004(r26)         # PI_INTMR: no interrupts
        bl      gpu_init
        bl      make_font

        # GQR0 = 0: psq_l and psq_st move plain floats. GQR3 stores (bits 2-0, type 7) signed
        # 16-bit integers, unscaled (bits 13-8 = 0): floats rounded to screen coordinates.
        li      r3, 0
        mtspr   GQR0, r3
        li      r3, 7
        mtspr   GQR3, r3
        lis     r30, consts@ha
        addi    r30, r30, consts@l

        # The spiral: point i at sqrt(i) from the middle, each turned by the golden angle
        # (137.5 degrees) from the one before. u is the unit vector of the angle, turned each
        # time by multiplying it by (cos 137.5, sin 137.5) like a complex number:
        #   u' = (cos, sin) * u.x + (-sin, cos) * u.y
        psq_l   f1, 0(r30), 0, 0        # u = (1, 0)
        psq_l   f2, 8(r30), 0, 0        # the matrix's columns: (cos, sin)
        psq_l   f3, 16(r30), 0, 0       #                       (-sin, cos)
        lfs     f6, 24(r30)             # i, as a float: 1, 2, 3...
        lfs     f7, 24(r30)             # 1
        lis     r14, points@ha
        addi    r14, r14, points@l
        li      r3, POINTS
        mtctr   r3
1:      frsqrte f8, f6                  # sqrt(i) = i / sqrt(i), from the estimate of
        fmuls   f8, f8, f6              # 1 / sqrt(i) (good to 1 part in 32: enough here)
        ps_muls0 f9, f1, f8             # the point: u * sqrt(i), both halves at once
        psq_st  f9, 0(r14), 0, 0        # stored as two floats (GQR0)
        addi    r14, r14, 8
        ps_muls0 f9, f2, f1             # turn u by the golden angle
        ps_madds1 f1, f3, f1, f9
        fadds   f6, f6, f7              # i + 1
        bdnz    1b

        psq_l   f20, 0(r30), 0, 0       # f20: the galaxy's rotation (cos, sin), from (1, 0)
        psq_l   f24, 32(r30), 0, 0      # f24: the scale in x and y (a tilted disc)
        psq_l   f25, 40(r30), 0, 0      # f25: the centre of the screen
        psq_l   f26, 48(r30), 0, 0      # f26: the turn each picture: (cos, sin) of 0.01
        lfs     f27, 56(r30)            # 0.5
        lfs     f28, 60(r30)            # 1.5

        li      r27, 1                  # picture number
frame:  # Turn the rotation by a little: rotation * (cos 0.01, sin 0.01), as for u. Rounding
        # would slowly change its length, so it is brought back to 1 by one Newton step:
        # length^2 = c^2 + s^2 (ps_mul, then ps_sum0 adds the two halves), and
        # 1 / length ~ 1.5 - 0.5 * length^2 when the length is near 1.
        ps_merge10 f22, f20, f20        # (s, c)
        ps_neg  f23, f22                # (-s, -c)
        ps_merge01 f21, f23, f22        # (-s, c): the matrix's second column
        ps_muls0 f9, f20, f26
        ps_madds1 f20, f21, f26, f9
        ps_mul  f9, f20, f20            # (c^2, s^2)
        ps_sum0 f9, f9, f9, f9          # c^2 + s^2
        fnmsubs f9, f9, f27, f28        # 1.5 - 0.5 * (c^2 + s^2)
        ps_muls0 f20, f20, f9
        ps_merge10 f22, f20, f20        # the matrix's columns for this picture:
        ps_neg  f23, f22                #   f20 (c, s) and f21 (-s, c)
        ps_merge01 f21, f23, f22

        lis     r4, untextured@ha       # the background; points untextured, 4 pixels
        addi    r4, r4, untextured@l
        li      r5, untextured_end - untextured
        bl      gp_copy

        # The points: opcode 0xB8 (points, vertex format 0) and their number, then for each
        # its position, colour and (unused) texture coordinates.
        li      r0, 0xb8
        stb     r0, 0(r31)
        li      r0, POINTS
        sth     r0, 0(r31)
        lis     r14, points@ha
        addi    r14, r14, points@l
        li      r15, 0                  # i
        li      r3, POINTS
        mtctr   r3
        li      r6, 0
2:      psq_l   f4, 0(r14), 0, 0        # (x, y)
        ps_muls0 f5, f20, f4            # (c, s) * x
        ps_madds1 f5, f21, f4, f5       # + (-s, c) * y: turned
        ps_madd f5, f5, f24, f25        # * scale + centre
        psq_st  f5, 0(r31), 0, 3        # x and y as 16-bit integers, into the FIFO
        srwi    r7, r15, 2              # the colour: white in the middle, violet out:
        subfic  r7, r7, 255             # red 255 - i / 4,
        mulli   r8, r15, 5
        srwi    r8, r8, 3
        subfic  r8, r8, 255             # green 255 - 5i / 8,
        slwi    r7, r7, 24
        slwi    r8, r8, 16
        or      r7, r7, r8
        ori     r7, r7, 0xffff          # blue and alpha 255
        stw     r7, 0(r31)
        stw     r6, 0(r31)              # s, t
        addi    r14, r14, 8
        addi    r15, r15, 1
        bdnz    2b

        lis     r4, textured@ha
        addi    r4, r4, textured@l
        li      r5, textured_end - textured
        bl      gp_copy
        lis     r25, caption_list@ha
        addi    r25, r25, caption_list@l
        bl      captions

        bl      show_frame
        addi    r27, r27, 1
        b       frame

# --------------------------------------------------------------------- drawing helpers

# A quad from r3, r4 (top left) to r5, r6 (bottom right) in the colour r7, with texture
# coordinates r8, r9 at the top left and r10, r11 at the bottom right (8 fraction bits:
# 256 is the whole width or height of the texture). Opcode 0x80: quads, vertex format 0.
quad:   li      r0, 0x80
        stb     r0, 0(r31)
        li      r0, 4
        sth     r0, 0(r31)
        sth     r3, 0(r31); sth r4, 0(r31); stw r7, 0(r31); sth r8, 0(r31); sth r9, 0(r31)    # top left: x, y, colour, s, t
        sth     r5, 0(r31); sth r4, 0(r31); stw r7, 0(r31); sth r10, 0(r31); sth r9, 0(r31)   # top right
        sth     r5, 0(r31); sth r6, 0(r31); stw r7, 0(r31); sth r10, 0(r31); sth r11, 0(r31)  # bottom right
        sth     r3, 0(r31); sth r6, 0(r31); stw r7, 0(r31); sth r8, 0(r31); sth r11, 0(r31)   # bottom left
        blr

# Draws the zero-terminated text r22 at r20, r21 in the colour r23, 16x16 pixels a
# character, with the font texture loaded. Leaves r22 after the terminating zero.
text:   mflr    r24
1:      lbz     r3, 0(r22)
        addi    r22, r22, 1
        cmpwi   r3, 0
        beq     2f
        subi    r9, r3, 32              # character n is at t = n * 8 / 512 of the texture
        slwi    r9, r9, 2
        addi    r11, r9, 4
        mr      r3, r20
        mr      r4, r21
        addi    r5, r20, 16
        addi    r6, r21, 16
        mr      r7, r23
        li      r8, 0
        li      r10, 256
        bl      quad
        addi    r20, r20, 16
        b       1b
2:      mtlr    r24
        blr

# Draws the captions from r25 on, each with a black shadow: x, y (halfwords), the colour
# (RGBA), the text; x = -1 ends them. The font texture must be loaded.
captions:
        mflr    r19
1:      lha     r20, 0(r25)
        cmpwi   r20, -1
        beq     2f
        lha     r21, 2(r25)
        addi    r20, r20, 2             # the shadow, 2 pixels down and to the right
        addi    r21, r21, 2
        addi    r22, r25, 8
        li      r23, 0x00ff             # opaque black
        bl      text
        lha     r20, 0(r25)
        lha     r21, 2(r25)
        lwz     r23, 4(r25)
        addi    r22, r25, 8
        bl      text
        addi    r25, r22, 3             # the next caption, word aligned
        rlwinm  r25, r25, 0, 0, 29
        b       1b
2:      mtlr    r19
        blr

# The font texture: I8, one byte of intensity a texel, which is also its alpha. Its tiles
# are 8x4 texels, so with a width of 8 the texels are simply in order: 8 bytes a row,
# character n in rows n * 8 to n * 8 + 7.
make_font:
        lis     r3, font@ha
        addi    r3, r3, font@l
        lis     r4, (CACHED + FONT_TEX)@h
        li      r5, 59 * 8              # rows
        mtctr   r5
1:      lbz     r6, 0(r3)
        addi    r3, r3, 1
        li      r7, 8
2:      extsb   r0, r6                  # bit 7 copied to the 24 bits above it
        srawi   r0, r0, 7               # then to all of them: 0 or -1
        stb     r0, 0(r4)               # a texel, $00 or $FF
        addi    r4, r4, 1
        slwi    r6, r6, 1
        andi.   r6, r6, 0xff
        subic.  r7, r7, 1
        bne     2b
        bdnz    1b
        lis     r3, (CACHED + FONT_TEX)@h
        li      r4, 59 * 64
        b       flush

# Writes the r4 bytes from r3 on from the data cache to RAM, where the GPU and the other
# devices read them: dcbst stores one 32-byte cache line if it was modified.
flush:  addi    r4, r4, 31
        srwi    r4, r4, 5
        mtctr   r4
1:      dcbst   0, r3
        addi    r3, r3, 32
        bdnz    1b
        sync                            # wait until the stores are done
        blr

# ------------------------------------------------------------------- video and the GPU

# The video interface (640x480 interlaced NTSC, showing XFB0), then the FIFO: in the
# processor interface (where the write-gather pipe writes) and in the command processor
# (which reads it), and the GPU's settings that never change.
gpu_init:
        mflr    r25
        lis     r5, vi_setup@ha
        addi    r5, r5, vi_setup@l
        addi    r6, r26, 0x2000
        li      r7, 0
1:      lwzx    r8, r5, r7
        stwx    r8, r6, r7
        addi    r7, r7, 4
        cmpwi   r7, vi_setup_end - vi_setup
        blt     1b
        li      r0, 0
        sth     r0, 2(r26)              # CP control: stopped while it is set up
        lis     r5, cp_fifo@ha
        addi    r5, r5, cp_fifo@l
1:      lhz     r6, 0(r5)
        lhz     r7, 2(r5)
        addi    r5, r5, 4
        sthx    r7, r26, r6
        cmpwi   r6, 0
        bne     1b
        lis     r3, FIFO@h
        stw     r3, 0x300c(r26)         # PI_FIFO_BASE, PI_FIFO_END, the write pointer
        lis     r4, (FIFO + FIFO_SIZE - 4)@h
        ori     r4, r4, (FIFO + FIFO_SIZE - 4)@l
        stw     r4, 0x3010(r26)
        stw     r3, 0x3014(r26)
        li      r0, 0x11                # CP control: read the FIFO, linked to the CPU
        sth     r0, 2(r26)
        lis     r4, gx_setup@ha
        addi    r4, r4, gx_setup@l
        li      r5, gx_setup_end - gx_setup
        bl      gp_copy
        bl      gp_flush
        mtlr    r25
        blr

# Ends a picture: the GPU copies it to the frame buffer not on screen and clears the EFB,
# then reaches a token (the frame number r27) that the CPU waits for. At the next field the
# video interface is switched to the new picture.
show_frame:
        mflr    r25
        rlwinm  r4, r27, 15, 16, 16     # (frame & 1) * 0x8000: XFB1 >> 5 - XFB0 >> 5
        lis     r3, 0x4b00 | (XFB0 >> 21)
        or      r3, r3, r4
        bl      gp_bp                   # BP 0x4B: copy destination >> 5
        lis     r3, 0x5200
        ori     r3, r3, 0x4803
        bl      gp_bp                   # BP 0x52: copy to an XFB, clear, clamp
        clrlwi  r4, r27, 16
        lis     r3, 0x4700
        or      r3, r3, r4
        bl      gp_bp                   # BP 0x47: token
        bl      gp_flush
1:      lhz     r3, PE_TOKEN(r26)
        clrlwi  r4, r27, 16
        cmpw    r3, r4
        bne     1b
        lwz     r3, 0x2030(r26)         # VI_DI0 and VI_DI1: clear their flags, then wait
        clrlwi  r3, r3, 1               # for either (one comes each field)
        stw     r3, 0x2030(r26)
        lwz     r3, 0x2034(r26)
        clrlwi  r3, r3, 1
        stw     r3, 0x2034(r26)
2:      lwz     r3, 0x2030(r26)
        lwz     r4, 0x2034(r26)
        or      r3, r3, r4
        andis.  r3, r3, 0x8000
        beq     2b
        rlwinm  r4, r27, 15, 16, 16     # VI_TFBL and VI_BFBL: the new picture
        lis     r3, 0x1000 | (XFB0 >> 21)
        or      r3, r3, r4
        stw     r3, 0x201c(r26)
        addi    r3, r3, 1280 >> 5
        stw     r3, 0x2024(r26)
        mtlr    r25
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

# Pushes what is left in the write-gather pipe to the FIFO with 32 bytes of NOPs.
gp_flush:
        li      r0, 0
        li      r3, 8
        mtctr   r3
1:      stw     r0, 0(r31)
        bdnz    1b
        blr

# ---------------------------------------------------------------------------------- data

        .align  2
consts: .float   1, 0                   # 0: (1, 0)
        .float  -0.737277, 0.675590     # 8: cos, sin of the golden angle, 137.5 degrees
        .float  -0.675590, -0.737277    # 16: -sin, cos
        .float  1, 0                    # 24: 1
        .float  11, 6                   # 32: scale: the spiral reaches 20, 220 pixels
        .float  320, 250                # 40: the centre
        .float  0.99995, 0.0099998      # 48: cos, sin of 0.01 (radians)
        .float  0.5, 1.5                # 56
points: .fill   POINTS * 8              # the spiral, x and y as floats

caption_list:
        .half   64, 24; .long 0xffe060ff; .asciz "PAIRED SINGLES: TWO FLOATS AT ONCE"; .align 2
        .half   80, 440; .long 0xc0c0c0ff; .asciz "TURNED IN 2 OPS, STORED AS S16"; .align 2
        .half   -1

untextured:
        bp      0xc0, 0x08fffa          # TEV colour: the rasterized colour
        bp      0xc1, 0x08ffd0          # TEV alpha: likewise
        bp      0x22, 24 << 8           # points 4 pixels wide (in sixths of a pixel)
        .byte   0x80                    # the background
        .half   4
        .half   0, 0; .long 0x080818ff; .half 0, 0
        .half   640, 0; .long 0x080818ff; .half 0, 0
        .half   640, 480; .long 0x180828ff; .half 0, 0
        .half   0, 480; .long 0x180828ff; .half 0, 0
untextured_end:
textured:                               # the texture times the colour, with the font
        bp      0xc0, 0x08f8af
        bp      0xc1, 0x08f2f0
font_texture:
        bp      0x80, 0x000000          # clamp, nearest texel
        bp      0x88, 7 | (511 << 10) | (1 << 20)       # 8x512, format 1 (I8)
        bp      0x94, FONT_TEX >> 5
        bp      0x30, 7                 # texture coordinate scale: width - 1
        bp      0x31, 511               #                           height - 1
textured_end:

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

# Command processor FIFO registers (offset from HW, value), ending at 0: base, end, high
# and low watermarks, read-write distance, write and read pointers.
cp_fifo:
        .half   0x20, FIFO & 0xffff, 0x22, FIFO >> 16
        .half   0x24, (FIFO + FIFO_SIZE - 4) & 0xffff, 0x26, (FIFO + FIFO_SIZE - 4) >> 16
        .half   0x28, (FIFO_SIZE - 0x4000) & 0xffff, 0x2a, (FIFO_SIZE - 0x4000) >> 16
        .half   0x2c, (FIFO_SIZE / 2) & 0xffff, 0x2e, (FIFO_SIZE / 2) >> 16
        .half   0x30, 0, 0x32, 0
        .half   0x34, FIFO & 0xffff, 0x36, FIFO >> 16
        .half   0x38, FIFO & 0xffff, 0x3a, FIFO >> 16
        .half   0, 0

# The GPU set up for 2D: x, y in pixels, a colour and texture coordinates per vertex.
gx_setup:
        cp      0x50, 0x00002200        # VCD_LO: position and colour 0, direct
        cp      0x60, 1                 # VCD_HI: texture coordinates 0, direct
        cp      0x70, 0x50e16006        # VAT_A, format 0: xy s16, RGBA8888, st s16 / 256
        cp      0x80, 0x80000000        # VAT_B
        cp      0x90, 0                 # VAT_C
        cp      0x30, 30 << 6           # matrix indexes: position 0, texture 30
        cp      0x40, 0
        xf      0x1018, 2               # the same in the transform unit
        .long   30 << 6, 0
        xf      0x1008, 1; .long 0x11   # the vertices carry a colour and texture coordinates
        xf      0x1009, 1; .long 1      # one colour channel
        xf      0x100e, 1; .long 1      # colour 0: from the vertex, no lighting
        xf      0x1010, 1; .long 1      # alpha 0: likewise
        xf      0x103f, 1; .long 1      # one texture coordinate generated...
        xf      0x1040, 1; .long 5 << 7 # ...from the vertex's (row 5), by a 2x4 matrix
        xf      0, 12                   # position matrix 0: identity
        .float  1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0
        xf      120, 8                  # texture matrix 30 (address 120): identity
        .float  1, 0, 0, 0, 0, 1, 0, 0
        xf      0x101a, 6               # viewport (the GPU's coordinates start at 342)
        .float  320, -240, 16777215, 342 + 320, 342 + 240, 16777215
        xf      0x1020, 7               # orthographic: x' = x / 320 - 1, y' = 1 - y / 240
        .float  0.003125, -1, -0.00416666667, 1, 0, -0.5
        .long   1
        bp      0x00, 0x000011          # GEN_MODE: 1 texture coordinate, 1 colour, 1 stage
        bp      0x01, 0x666666; bp 0x02, 0x666666; bp 0x03, 0x666666; bp 0x04, 0x666666  # samples: pixel centre
        bp      0x20, 0x156156; bp 0x21, 0x3d5335         # scissor: 342,342 to 981,821
        bp      0x59, 0x02acab          # scissor offset: 342/2, 342/2
        bp      0x28, 0x3bf040          # TEV stage 0: texture map 0, coordinates 0, colour 0
        bp      0xc0, 0x08f8af          # TEV colour: texture x rasterized colour
        bp      0xc1, 0x08f2f0          # TEV alpha: likewise
        bp      0xf6, 0x000004; bp 0xf7, 0x00000e         # swap table 0: r, g, b, a
        bp      0xf3, 0x3c0000          # alpha test: passes when alpha > 0
        bp      0x40, 0                 # no depth test
        bp      0x41, 0x000018          # colour and alpha updates, no blending
        bp      0x42, 0; bp 0x43, 0     # RGB8 and 24-bit Z
        bp      0x84, 0                 # texture map 0: no mipmaps
        bp      0x8c, 0x0d8000; bp 0x90, 0x0dc000         # its cache in texture memory
        bp      0x49, 0; bp 0x4a, 0x077e7f                # copies: from 0,0, 640x480
        bp      0x4d, 1280 >> 5; bp 0x4e, 0x000100        # to 1280-byte lines, unscaled
        bp      0x4f, 0x00ff00; bp 0x50, 0; bp 0x51, 0xffffff     # cleared to black, far
        bp      0x53, 0x595000; bp 0x54, 0x000015         # vertical filter 0 0 21 22 21 0 0
gx_setup_end:

# 5x7 characters in 8x8 cells, ASCII 32 (space) to 90 (Z): 8 bytes each, the top row first
font:   .long   0x00000000, 0x00000000, 0x10101010, 0x10001000, 0x28280000, 0x00000000, 0x00000000, 0x00000000   #   ! " #
        .long   0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x10102000, 0x00000000   # $ % & '
        .long   0x08102020, 0x20100800, 0x20100808, 0x08102000, 0x00000000, 0x00000000, 0x0010107c, 0x10100000   # ( ) * +
        .long   0x00000000, 0x30102000, 0x0000007c, 0x00000000, 0x00000000, 0x00303000, 0x00040810, 0x20400000   # , - . /
        .long   0x38444c54, 0x64443800, 0x10301010, 0x10103800, 0x38440408, 0x10207c00, 0x7c081008, 0x04443800   # 0 1 2 3
        .long   0x08182848, 0x7c080800, 0x7c407804, 0x04443800, 0x18204078, 0x44443800, 0x7c040810, 0x20202000   # 4 5 6 7
        .long   0x38444438, 0x44443800, 0x3844443c, 0x04083000, 0x00303000, 0x30300000, 0x00000000, 0x00000000   # 8 9 : ;
        .long   0x00000000, 0x00000000, 0x00007c00, 0x7c000000, 0x00000000, 0x00000000, 0x38440408, 0x10001000   # < = > ?
        .long   0x00000000, 0x00000000, 0x3844447c, 0x44444400, 0x78444478, 0x44447800, 0x38444040, 0x40443800   # @ A B C
        .long   0x78444444, 0x44447800, 0x7c404078, 0x40407c00, 0x7c404078, 0x40404000, 0x3844405c, 0x44443c00   # D E F G
        .long   0x4444447c, 0x44444400, 0x38101010, 0x10103800, 0x1c080808, 0x08483000, 0x44485060, 0x50484400   # H I J K
        .long   0x40404040, 0x40407c00, 0x446c5454, 0x44444400, 0x44446454, 0x4c444400, 0x38444444, 0x44443800   # L M N O
        .long   0x78444478, 0x40404000, 0x38444444, 0x54483400, 0x78444478, 0x50484400, 0x3c404038, 0x04047800   # P Q R S
        .long   0x7c101010, 0x10101000, 0x44444444, 0x44443800, 0x44444444, 0x44281000, 0x44444454, 0x54542800   # T U V W
        .long   0x44442810, 0x28444400, 0x44442810, 0x10101000, 0x7c040810, 0x20407c00                           # X Y Z

