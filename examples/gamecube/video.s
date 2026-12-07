# Video: a test card drawn by the CPU straight into the frame buffer that the video interface shows.
# The video interface (VI) is set to 640x480 interlaced NTSC and scans an external frame
# buffer (XFB) in main RAM, in YUV 4:2:2: one 32-bit word for two pixels. The CPU fills it
# with a gradient, eight colour bars from a palette converted from RGB at assembly time, and
# text from an 8x8 font, without using the GPU at all.
#
#   necro -t gamecube -o video.dol examples/gamecube/video.s

XFB             = 0x00800000    # the frame buffer (physical): 640x480, 1280 bytes a line
UNCACHED        = 0xc0000000    # RAM without the data cache: what the CPU writes there is
                                # in RAM at once, where the VI reads it
HW              = 0xcc000000    # the hardware registers

# The picture is drawn as 320x240 "big pixels": one 32-bit word (two screen pixels) wide and
# two lines tall, since the interlaced VI shows the even lines in one field and the odd
# lines in the next. A big pixel at x, y is the word at XFB + y * 2560 + x * 4 and the same
# word one line (1280 bytes) below.

# A palette entry: an RGB colour as a YUV pair of pixels, Y Cb Y Cr (ITU-R BT.601: Y from
# 16 to 235, Cb and Cr from 16 to 240 with 128 for grey). Both pixels get the same colour.
.macro yuv r, g, b
        .long   ((16 + (66 * (r) + 129 * (g) + 25 * (b) + 128) / 256) << 24) | (((32896 - 38 * (r) - 74 * (g) + 112 * (b)) / 256) << 16) | ((16 + (66 * (r) + 129 * (g) + 25 * (b) + 128) / 256) << 8) | ((32896 + 112 * (r) - 94 * (g) - 18 * (b)) / 256)
.endmacro

start:  mfmsr   r3
        rlwinm  r3, r3, 0, 17, 15       # MSR[EE] off: no interrupts
        ori     r3, r3, 0x2000          # MSR[FP] on
        mtmsr   r3
        isync
        lis     r1, 0x8070              # a stack below the frame buffer
        stwu    r1, -32(r1)
        lis     r26, HW@h
        li      r0, 0
        stw     r0, 0x3004(r26)         # PI_INTMR: every interrupt source masked

        # The VI registers, written in order from a table: timing for 480i NTSC, the frame
        # buffer addresses, then the scaling and filters. VI_DCR (in the first word, after
        # VI_VTR) enables the output.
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

        lis     r31, (UNCACHED + XFB)@h # r31: the frame buffer, uncached
        lis     r30, palette@ha         # r30: the palette
        addi    r30, r30, palette@l

        # background: a vertical gradient from dark to lighter blue, one word per line
        li      r4, 0
gradient:
        srwi    r7, r4, 3               # Y = 32 + line / 8
        addi    r7, r7, 32
        slwi    r8, r7, 24
        slwi    r7, r7, 8
        or      r7, r7, r8
        oris    r7, r7, 0x00a0          # Cb = $A0: bluish
        ori     r7, r7, 0x0078          # Cr = $78
        li      r3, 0
        li      r5, 320
        li      r6, 1
        bl      fill_rect
        addi    r4, r4, 1
        cmpwi   r4, 240
        blt     gradient

        # a grey frame round the colour bars, then the bars: palette entries 0 to 7
        li      r3, 28
        li      r4, 96
        li      r5, 264
        li      r6, 72
        lwz     r7, 8 * 4(r30)
        bl      fill_rect
        li      r29, 0                  # bar number
bars:   slwi    r3, r29, 5              # x = 32 + 32 * n
        addi    r3, r3, 32
        li      r4, 100
        li      r5, 32
        li      r6, 64
        slwi    r7, r29, 2
        lwzx    r7, r30, r7
        bl      fill_rect
        addi    r29, r29, 1
        cmpwi   r29, 8
        blt     bars

        # the captions, each with a black shadow one big pixel down and to the right
        lis     r28, captions@ha
        addi    r28, r28, captions@l
captions_loop:
        lhz     r3, 0(r28)              # x, y, palette entry, then the text
        cmplwi  r3, 0xffff
        beq     captions_done
        lhz     r4, 2(r28)
        addi    r3, r3, 1
        addi    r4, r4, 1
        addi    r5, r28, 6
        lwz     r7, 7 * 4(r30)
        bl      draw_text
        lhz     r3, 0(r28)
        lhz     r4, 2(r28)
        lhz     r7, 4(r28)
        slwi    r7, r7, 2
        lwzx    r7, r30, r7
        addi    r5, r28, 6
        bl      draw_text
        addi    r28, r5, 2              # the next caption, halfword aligned
        rlwinm  r28, r28, 0, 0, 30
        b       captions_loop

captions_done:
        # Nothing more to do: the VI shows the frame buffer by itself, 60 fields a second.
        # (Dolphin, with its default "Store XFB Copies to Texture Only" setting, shows a frame
        # buffer the CPU writes as it is the first time and does not notice later changes;
        # animated examples draw with the GPU instead, see gx.s.)
idle:   b       idle

# Fills r5 x r6 big pixels at r3, r4 with the YUV word r7.
fill_rect:
        mulli   r8, r4, 2560
        add     r8, r8, r31
        slwi    r9, r3, 2
        add     r8, r8, r9
1:      mtctr   r5
        mr      r9, r8
2:      stw     r7, 0(r9)               # the even line
        stw     r7, 1280(r9)            # and the odd line under it
        addi    r9, r9, 4
        bdnz    2b
        addi    r8, r8, 2560
        subic.  r6, r6, 1
        bne     1b
        blr

# Draws the zero-terminated text at r5 at r3, r4 (big pixels) in the YUV word r7, with
# the 8x8 font (ASCII 32 to 90). Leaves r5 on the terminating zero.
draw_text:
        lis     r10, font@ha
        addi    r10, r10, font@l
        mulli   r8, r4, 2560
        add     r8, r8, r31
        slwi    r9, r3, 2
        add     r8, r8, r9              # top left of the character
1:      lbz     r11, 0(r5)
        cmpwi   r11, 0
        beqlr
        addi    r5, r5, 1
        subi    r11, r11, 32
        slwi    r11, r11, 3
        add     r11, r11, r10           # its 8 rows, one byte each, bit 7 on the left
        mr      r9, r8
        li      r12, 8
2:      lbz     r0, 0(r11)
        addi    r11, r11, 1
        slwi    r0, r0, 24              # the leftmost pixel in the sign bit
        mr      r6, r9
3:      cmpwi   r0, 0
        beq     5f                      # no more pixels on this row
        bge     4f
        stw     r7, 0(r6)
        stw     r7, 1280(r6)
4:      addi    r6, r6, 4
        slwi    r0, r0, 1
        b       3b
5:      addi    r9, r9, 2560
        subic.  r12, r12, 1
        bne     2b
        addi    r8, r8, 8 * 4           # the next character, 8 big pixels on
        b       1b

# ---------------------------------------------------------------------------------- data

        .align  2
palette:
        yuv     255, 255, 255           # 0 white
        yuv     255, 220, 40            # 1 yellow
        yuv     40, 220, 230            # 2 cyan
        yuv     60, 200, 60             # 3 green
        yuv     220, 60, 220            # 4 magenta
        yuv     230, 50, 50             # 5 red
        yuv     50, 70, 230             # 6 blue
        yuv     0, 0, 0                 # 7 black
        yuv     110, 110, 130           # 8 grey

# x, y (big pixels), palette entry, text
captions:
        .half   104, 32, 1
        .asciz  "NECROASSEMBLER"
        .align  1
        .half   64, 56, 0
        .asciz  "GAMECUBE VIDEO INTERFACE"
        .align  1
        .half   76, 188, 2
        .asciz  "640X480 YUV 4:2:2 XFB"
        .align  1
        .half   92, 206, 0
        .asciz  "DRAWN BY THE CPU"
        .align  1
        .half   0xffff

# Video interface registers from 0xCC002000: 640x480 interlaced NTSC timing, the frame
# buffer (the even lines at XFB, the odd ones a line of 1280 bytes later), two display
# interrupts left disabled, 40 reads of 32 bytes (640 pixels) a line with a stride of two
# lines, no scaling, and the anti-aliasing filter coefficients.
vi_setup:
        .long   0x0f060001, 0x476901ad, 0x02ea5140, 0x00030018
        .long   0x00020019, 0x410c410c, 0x40ed40ed
        .long   0x10000000 | (XFB >> 5), 0
        .long   0x10000000 | ((XFB + 1280) >> 5), 0
        .long   0, 0x110701ae, 0x10010001, 0x00010001, 0x00010001
        .long   0, 0, 0x28500100, 0x1ae771f0, 0x0db4a574, 0x00c1188e
        .long   0xc4c0cbe2, 0xfcecdecf, 0x13130f08, 0x00080c0f
        .long   0x00ff0000, 0, 0x02800000, 0x000000ff, 0x00ff00ff, 0x00ff00ff
vi_setup_end:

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
