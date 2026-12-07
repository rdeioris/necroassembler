# DMA: eight frames of animation kept in the auxiliary RAM (ARAM), brought back by DMA one at a time.
# The GameCube's 16 MiB of ARAM is not in the CPU's address space: the DSP interface moves
# blocks between it and main RAM by DMA. At start-up the CPU draws eight 64x64 RGB565 frames
# of rings, sends all 64 KiB to ARAM in one DMA and wipes them from main RAM. Then every
# fourth picture another DMA copies the next frame from ARAM over the texture the GPU draws,
# so what moves on screen comes from ARAM.
#
#   necro -t gamecube -o dma.dol examples/gamecube/dma.s

XFB0            = 0x00800000    # two frame buffers (physical), 640x480 YUV
XFB1            = 0x00900000
FIFO            = 0x00b00000    # the GPU's command FIFO
FIFO_SIZE       = 0x40000
FONT_TEX        = 0x00c00000    # the font texture (physical), 8x512 I8
TEX             = 0x00c10000    # the texture drawn: one 64x64 RGB565 frame
FRAMES          = 0x00d00000    # the eight frames, in main RAM at start-up
FRAME_SIZE      = 64 * 64 * 2   # 8 KiB
ARAM_FRAMES     = 0x00100000    # where they go in ARAM
CACHED          = 0x80000000    # RAM through the CPU's data cache
HW              = 0xcc000000
PE_TOKEN        = 0x100e

# DSP interface registers (offsets from HW)
DSP_CONTROL     = 0x500a        # 16 bits; bit 9: an ARAM DMA is running
AR_DMA_MMADDR   = 0x5020        # main memory address (physical, 32-byte aligned)
AR_DMA_ARADDR   = 0x5024        # ARAM address
AR_DMA_CNT      = 0x5028        # bit 31: 0 to ARAM, 1 from ARAM; the length in bytes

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

        # The eight frames: concentric rings, their colour from a 32-colour cycle indexed by
        # the distance from the middle, moved on by 4 colours from one frame to the next.
        li      r14, 0                  # frame
make_frame:
        lis     r7, (CACHED + FRAMES)@h
        mulli   r0, r14, FRAME_SIZE
        add     r7, r7, r0
        li      r5, 4                   # 64 texels wide: 16 tiles a row
        li      r4, 0
1:      li      r3, 0
2:      subi    r10, r3, 32             # (x - 32)^2 + (y - 32)^2, / 32
        mullw   r10, r10, r10
        subi    r11, r4, 32
        mullw   r11, r11, r11
        add     r10, r10, r11
        srwi    r10, r10, 5
        slwi    r11, r14, 2             # - 4 * frame: the rings move outwards
        subf    r10, r11, r10
        bl      colour
        bl      texel
        addi    r3, r3, 1
        cmpwi   r3, 64
        blt     2b
        addi    r4, r4, 1
        cmpwi   r4, 64
        blt     1b
        addi    r14, r14, 1
        cmpwi   r14, 8
        blt     make_frame
        lis     r3, (CACHED + FRAMES)@h # the DMA reads RAM: write the cache back
        lis     r4, (8 * FRAME_SIZE)@h
        ori     r4, r4, (8 * FRAME_SIZE)@l
        bl      flush

        # Main RAM to ARAM: the addresses, then the length with bit 31 clear. Writing the
        # length starts the DMA; DSP_CONTROL bit 9 stays set until it is done.
        lis     r3, FRAMES@h
        lis     r4, ARAM_FRAMES@h
        lis     r5, (8 * FRAME_SIZE)@h
        ori     r5, r5, (8 * FRAME_SIZE)@l
        bl      aram_dma

        # Wipe the frames from main RAM (through the cache, then written back): from now
        # on they only exist in ARAM.
        lis     r3, (CACHED + FRAMES)@h
        li      r0, 0
        lis     r4, (8 * FRAME_SIZE / 4)@h
        ori     r4, r4, (8 * FRAME_SIZE / 4)@l
        mtctr   r4
3:      stw     r0, 0(r3)
        addi    r3, r3, 4
        bdnz    3b
        lis     r3, (CACHED + FRAMES)@h
        lis     r4, (8 * FRAME_SIZE)@h
        ori     r4, r4, (8 * FRAME_SIZE)@l
        bl      flush

        li      r27, 1                  # picture number
frame:  # ARAM to main RAM: frame (picture / 4) % 8 over the texture. The GPU reads the
        # texture from RAM, where the DMA writes, so no cache is involved.
        rlwinm  r28, r27, 30, 29, 31
        lis     r3, TEX@h
        ori     r3, r3, TEX@l
        slwi    r4, r28, 13             # * FRAME_SIZE
        addis   r4, r4, ARAM_FRAMES@h
        lis     r5, 0x8000              # from ARAM
        ori     r5, r5, FRAME_SIZE
        bl      aram_dma

        lis     r4, untextured@ha       # the background, the frame round the picture
        addi    r4, r4, untextured@l
        li      r5, untextured_end - untextured
        bl      gp_copy
        li      r3, 152
        li      r4, 92
        li      r5, 488
        li      r6, 428
        lis     r7, 0x8090
        ori     r7, r7, 0xa0ff
        bl      quad
        lis     r4, frame_texture@ha    # the texture: TEV back to the texture, and the
        addi    r4, r4, frame_texture@l # GPU's texture cache told it has changed
        li      r5, frame_texture_end - frame_texture
        bl      gp_copy
        li      r3, 160                 # 64x64 texels at 5 pixels each
        li      r4, 100
        li      r5, 480
        li      r6, 420
        li      r7, -1
        li      r8, 0
        li      r9, 0
        li      r10, 256
        li      r11, 256
        bl      quad

        lis     r22, from_text@ha       # "FRAME n FROM ARAM": the frame's number
        addi    r22, r22, from_text@l
        addi    r0, r28, '0'
        stb     r0, 6(r22)
        lis     r4, font_texture@ha
        addi    r4, r4, font_texture@l
        li      r5, 25
        bl      gp_copy
        lis     r25, caption_list@ha
        addi    r25, r25, caption_list@l
        bl      captions

        bl      show_frame
        addi    r27, r27, 1
        b       frame

# An ARAM DMA of r5 (direction and length) between main RAM r3 and ARAM r4, waited for.
aram_dma:
        stw     r3, AR_DMA_MMADDR(r26)
        stw     r4, AR_DMA_ARADDR(r26)
        stw     r5, AR_DMA_CNT(r26)     # starts it
1:      lhz     r0, DSP_CONTROL(r26)
        andi.   r0, r0, 0x200
        bne     1b
        blr

# The RGB565 colour of step r10 (modulo 32) of the colour cycle in r6: red, green and blue
# rise and fall as triangles a third of a cycle apart.
colour: mflr    r12
        mr      r11, r10
        bl      triangle
        slwi    r6, r11, 12             # red: 0-15 to bits 15-12 (5 bits from 11)
        addi    r11, r10, 11
        bl      triangle
        slwi    r0, r11, 7              # green: bits 10-7 (6 bits from 5)
        or      r6, r6, r0
        addi    r11, r10, 22
        bl      triangle
        slwi    r0, r11, 1              # blue: bits 4-1
        or      r6, r6, r0
        mtlr    r12
        blr
# r11 % 32 folded to 0-15-0.
triangle:
        andi.   r11, r11, 31
        cmpwi   r11, 16
        bltlr
        subfic  r11, r11, 31
        blr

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

# Stores the 16-bit texel r6 at x = r3, y = r4 of the texture at r7, in a format with 4x4
# tiles of 16-bit texels (RGB565, RGB5A3, IA8) that is 4 << r5 texels wide. The tiles go
# left to right, then top to bottom, 32 bytes each, a row of 4 texels after the other.
texel:  srwi    r8, r4, 2               # the tile: (y / 4) * tiles a row + x / 4
        slw     r8, r8, r5
        srwi    r9, r3, 2
        add     r8, r8, r9
        slwi    r8, r8, 5
        rlwinm  r9, r4, 3, 27, 28       # + (y % 4) * 8
        add     r8, r8, r9
        rlwinm  r9, r3, 1, 29, 30       # + (x % 4) * 2
        add     r8, r8, r9
        sthx    r6, r7, r8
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
caption_list:
        .half   144, 24; .long 0xffe060ff; .asciz "DMA: ARAM TO RAM, 8 KB"; .align 2
        .half   184, 444; .long 0xffffffff
from_text:
        .asciz  "FRAME 0 FROM ARAM"; .align 2
        .half   -1

untextured:
        bp      0xc0, 0x08fffa          # TEV colour: the rasterized colour
        bp      0xc1, 0x08ffd0          # TEV alpha: likewise
        .byte   0x80                    # the background
        .half   4
        .half   0, 0; .long 0x302018ff; .half 0, 0
        .half   640, 0; .long 0x302018ff; .half 0, 0
        .half   640, 480; .long 0x181020ff; .half 0, 0
        .half   0, 480; .long 0x181020ff; .half 0, 0
untextured_end:
frame_texture:
        bp      0xc0, 0x08f8af          # TEV: texture x rasterized colour
        bp      0xc1, 0x08f2f0
        bp      0x80, 0x000000          # clamp, nearest texel
        bp      0x88, 63 | (63 << 10) | (4 << 20)       # 64x64, format 4 (RGB565)
        bp      0x94, TEX >> 5
        bp      0x30, 63
        bp      0x31, 63
        bp      0x66, 0x001000          # invalidate the texture cache (both halves of it),
        bp      0x66, 0x001100          # which may hold the last frame
frame_texture_end:

# Texture map 0 set to a texture: wrapping and filtering, size and format, address, and
# the size by which texture coordinates are scaled (25 bytes each).
font_texture:
        bp      0x80, 0x000000          # clamp, nearest texel
        bp      0x88, 7 | (511 << 10) | (1 << 20)       # 8x512, format 1 (I8)
        bp      0x94, FONT_TEX >> 5
        bp      0x30, 7                 # texture coordinate scale: width - 1
        bp      0x31, 511               #                           height - 1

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

