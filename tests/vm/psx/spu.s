# necro-vm test: the SPU. Five ADPCM blocks go into sound RAM through the transfer FIFO; voices
# 1-5 play them with linear and exponential envelopes, FM (voice 2 from voice 1), noise (voice 4)
# and a sweeping volume (voice 5), voices 1 and 3 into a small reverb, with the SPU IRQ on block
# C's address. After 2048 samples voice 1 is keyed off; 256 samples later the voice registers,
# the capture buffers and the reverb work area are read back for compare.py to check against
# MAME. Samples are counted with timer 2's IRQ, every 64 samples (49 152 cycles of the system
# clock): MAME's SPUSTAT reads 0, so neither its capture half (bit 11) nor the transfer mode
# (bits 4-5) can be waited on there (SPUSTAT is only read back), and MAME's timer 2 in mode
# 208h (system clock / 8, reset at the target, no IRQ) ran past its target.
#
# Read-back at OUT (80100000h), offsets:
#   000h  ENDX, voices 0-15 then 16-23 (two halfwords)
#   004h  voices 0-5, 8 bytes each: ENVX, LSAX, current volume L, current volume R (to 034h)
#   034h  SPUSTAT (halfword; 036h is 0)
#   038h  I_STAT & 200h, the SPU IRQ (word)
#   100h  sound RAM 00000h-00FFFh: the capture buffers (CD L, CD R, voice 1, voice 3; to 1100h)
#   1100h sound RAM 7F000h-7F7FFh: the reverb work area's first 2 KiB (to 1900h)
#   1900h sound RAM 01000h-0107Fh: the blocks uploaded (and 48 bytes after them; to 1980h)

        .include "check.inc"

OUT     = 0x80100000
SPU_VOICE = 0x1F801C00          # voice n's registers at n * 16
V_VOL_L = 0
V_VOL_R = 2
V_PITCH = 4
V_START = 6                     # start address / 8
V_ADSR1 = 8
V_ADSR2 = 10
V_ENVX  = 12
V_LSAX  = 14                    # loop (repeat) address / 8
SPU_REVERB_VOL = 0x1F801D84
SPU_FM  = 0x1F801D90
SPU_NOISE = 0x1F801D94
SPU_REVERB_ON = 0x1F801D98
SPU_ENDX = 0x1F801D9C
SPU_REVERB_BASE = 0x1F801DA2
SPU_IRQ_ADDR = 0x1F801DA4
SPU_TRANSFER = 0x1F801DA6       # transfer address / 8
SPU_FIFO = 0x1F801DA8
SPU_TRANSFER_CT = 0x1F801DAC
SPU_REVERB = 0x1F801DC0         # the 32 reverb configuration registers
SPU_VOL_NOW = 0x1F801E00        # current volume L, R of voice n at 4n

SAMPLES = 0x1000                # the blocks in sound RAM: A, B, C, D, the silent one
BLOCK_A = SAMPLES / 8
BLOCK_B = BLOCK_A + 2
BLOCK_C = BLOCK_A + 4
BLOCK_D = BLOCK_A + 6
SILENT  = BLOCK_A + 8
REVERB_BASE = 0x7F000

# SPUCNT: enable, unmute, noise shift 8 step 1, reverb master, IRQ. (SPUSTAT bit 11 and the
# capture IRQs need bit 2 or 3 of the transfer control, 1ACh, not of SPUCNT: its 4 sets it.)
CNT_ON  = 0xC000
CNT_PLAY = CNT_ON | (8 << 10) | (1 << 8) | 0x80 | 0x40
ADSR1_LIN = (10 << 10) | (4 << 4) | 8   # linear attack shift 10, decay shift 4, sustain level 8
ADSR1_EXP = 0x8000 | (8 << 10) | (4 << 4) | 15  # exponential attack shift 8
ADSR2   = 0x8000 | 0x4000 | (12 << 8) | 10  # sustain exponential decrease shift 12, linear release 10
SWEEP   = 0x8000 | 0x4000 | 0x2000 | (5 << 2)   # exponential decrease, shift 5

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)
        sw      $zero, I_STAT-IO($fp)

        # 1. the SPU off, then on with transfers stopped
        sh      $zero, SPU_CNT-IO($fp)
1:      lhu     $t0, SPU_STAT-IO($fp)
        nop
        andi    $t0, $t0, 0x3F
        bnez    $t0, 1b
        nop
        li      $t0, CNT_ON
        sh      $t0, SPU_CNT-IO($fp)
        li      $t0, 4                  # transfer control: normal
        sh      $t0, SPU_TRANSFER_CT-IO($fp)
        li      $t0, 0x3FFF
        sh      $t0, SPU_MAIN_VOL_L-IO($fp)
        sh      $t0, SPU_MAIN_VOL_R-IO($fp)
        sh      $zero, SPU_REVERB_VOL-IO($fp)
        sh      $zero, SPU_REVERB_VOL+2-IO($fp)

        # 2. the blocks to sound RAM, 32 halfwords at a time
        li      $t0, BLOCK_A
        sh      $t0, SPU_TRANSFER-IO($fp)
        la      $a0, blocks
        jal     upload
        li      $a1, 32
        jal     upload
        li      $a1, 5 * 16 / 2 - 32    # the rest of the five blocks

        # 3. the voices
        la      $s0, voices
        li      $s1, SPU_VOICE + 16     # voice 1
        li      $s2, 5
2:      lhu     $t0, 0($s0)
        lhu     $t1, 2($s0)
        lhu     $t2, 4($s0)
        lhu     $t3, 6($s0)
        lhu     $t4, 8($s0)
        lhu     $t5, 10($s0)
        sh      $t0, V_VOL_L($s1)
        sh      $t0, V_VOL_R($s1)
        sh      $t1, V_PITCH($s1)
        sh      $t2, V_START($s1)
        sh      $t3, V_ADSR1($s1)
        sh      $t4, V_ADSR2($s1)
        sh      $t5, V_LSAX($s1)
        addiu   $s0, $s0, 12
        addiu   $s2, $s2, -1
        bnez    $s2, 2b
        addiu   $s1, $s1, 16
        li      $t0, 1 << 2             # voice 2: FM from voice 1
        sh      $t0, SPU_FM-IO($fp)
        sh      $zero, SPU_FM+2-IO($fp)
        li      $t0, 1 << 4             # voice 4: noise
        sh      $t0, SPU_NOISE-IO($fp)
        sh      $zero, SPU_NOISE+2-IO($fp)
        li      $t0, (1 << 1) | (1 << 3)        # voices 1 and 3 into the reverb
        sh      $t0, SPU_REVERB_ON-IO($fp)
        sh      $zero, SPU_REVERB_ON+2-IO($fp)

        # the reverb: base, then all 32 configuration registers
        li      $t0, REVERB_BASE / 8
        sh      $t0, SPU_REVERB_BASE-IO($fp)
        la      $t0, reverb
        li      $t1, SPU_REVERB
        li      $t2, 32
3:      lhu     $t3, 0($t0)
        addiu   $t0, $t0, 2
        addiu   $t2, $t2, -1
        sh      $t3, 0($t1)
        bnez    $t2, 3b
        addiu   $t1, $t1, 2

        li      $t0, BLOCK_C            # the IRQ on block C
        sh      $t0, SPU_IRQ_ADDR-IO($fp)
        li      $t0, CNT_PLAY
        sh      $t0, SPU_CNT-IO($fp)

        # voice 5's fixed volume reaches its level, then it sweeps down from there
        jal     wait64
        li      $a0, 4
        li      $t0, SWEEP
        li      $t1, SPU_VOICE + 5 * 16
        sh      $t0, V_VOL_L($t1)
        sh      $t0, V_VOL_R($t1)

        # 4. key on voices 1-5; 2048 samples; key off voice 1; 256 samples
        li      $t0, 0x3E
        sh      $t0, SPU_KEY_ON-IO($fp)
        sh      $zero, SPU_KEY_ON+2-IO($fp)
        jal     wait64
        li      $a0, 32
        li      $t0, 1 << 1
        sh      $t0, SPU_KEY_OFF-IO($fp)
        sh      $zero, SPU_KEY_OFF+2-IO($fp)
        jal     wait64
        li      $a0, 4

        # 5. the read-back
        la      $s0, OUT
        li      $t0, SPU_ENDX
        lhu     $t1, 0($t0)
        lhu     $t2, 2($t0)
        sh      $t1, 0($s0)
        sh      $t2, 2($s0)
        li      $t0, SPU_VOICE
        li      $t1, SPU_VOL_NOW
        addiu   $t2, $s0, 4
        li      $t3, 6
4:      lhu     $t4, V_ENVX($t0)
        lhu     $t5, V_LSAX($t0)
        lhu     $t6, 0($t1)
        lhu     $t7, 2($t1)
        sh      $t4, 0($t2)
        sh      $t5, 2($t2)
        sh      $t6, 4($t2)
        sh      $t7, 6($t2)
        addiu   $t0, $t0, 16
        addiu   $t1, $t1, 4
        addiu   $t3, $t3, -1
        bnez    $t3, 4b
        addiu   $t2, $t2, 8
        lhu     $t0, SPU_STAT-IO($fp)
        lw      $t1, I_STAT-IO($fp)
        sw      $t0, 0x34($s0)          # the halfword and a zero above it
        andi    $t1, $t1, 0x200
        sw      $t1, 0x38($s0)

        lw      $t0, DPCR-IO($fp)       # DMA 4 on (bit 19)
        lui     $t1, 0x0008
        or      $t0, $t0, $t1
        sw      $t0, DPCR-IO($fp)
        li      $a0, BLOCK_A            # first, while the FIFO is empty: after a DMA read
        la      $a1, OUT + 0x1900       # necro-vm's FIFO keeps what it fetched since, which
        jal     dma_read                # the next read gets first (psx-spx doesn't say)
        li      $a2, 2
        li      $a0, 0
        la      $a1, OUT + 0x100
        jal     dma_read
        li      $a2, 0x1000 / 64
        li      $a0, REVERB_BASE / 8
        la      $a1, OUT + 0x1100
        jal     dma_read
        li      $a2, 0x800 / 64

        # 6. what both sides agree on by construction
        lhu     $t0, 0($s0)
        lw      $t1, 0x38($s0)
        lhu     $t2, 4 + 3 * 8($s0)     # voice 3's ENVX
        andi    $t0, $t0, 1 << 3
        expect  $t2, 0, 3               # loop end without repeat: released at level 0

        # checks 1 and 2 without a branch: voice 3 reached block C's loop end (ENDX bit 3) and
        # touched the IRQ address (I_STAT bit 9). MAME misses both, so this way it runs the same
        # instructions as necro-vm and only RESULT differs (1 there), a known MAME difference.
        xori    $t0, $t0, 1 << 3        # 0 if the ENDX bit is set
        xori    $t1, $t1, 0x200         # 0 if the SPU IRQ came
        sltu    $t0, $zero, $t0
        sltu    $t1, $zero, $t1
        subu    $t0, $zero, $t0         # all ones if check 1 failed
        subu    $t1, $zero, $t1         # all ones if check 2 failed
        andi    $t1, $t1, 0x600D ^ 2
        li      $k0, 0x600D
        xor     $k0, $k0, $t1           # 2 if check 2 failed
        xori    $t3, $k0, 1
        and     $t3, $t3, $t0
        b       report
        xor     $k0, $k0, $t3           # 1 if check 1 failed (it comes first)
        report_here

# Sends $a1 halfwords from $a0 (left past them) to the FIFO, writes them with transfer mode 1
# (manual write) and waits for SPUSTAT's busy bit (10) to drop, then stops the transfer.
upload: lhu     $t0, 0($a0)
        addiu   $a0, $a0, 2
        addiu   $a1, $a1, -1
        bnez    $a1, upload
        sh      $t0, SPU_FIFO-IO($fp)
        li      $t0, CNT_ON | 0x10
        sh      $t0, SPU_CNT-IO($fp)
1:      lhu     $t0, SPU_STAT-IO($fp)
        nop
        andi    $t0, $t0, 0x400
        bnez    $t0, 1b
        nop
        li      $t0, CNT_ON
        jr      $ra
        sh      $t0, SPU_CNT-IO($fp)

# Waits for $a0 times 64 samples: timer 2 counts the system clock up to 49 152 and starts again,
# raising IRQ 6 each time (polled in I_STAT and acknowledged; writing the mode resets the count).
wait64: li      $t0, 49152
        sh      $t0, T2_TARGET-IO($fp)
        li      $t0, 0xFFBF
        sw      $t0, I_STAT-IO($fp)     # acknowledge IRQ 6 only
        li      $t0, 0x0058             # reset at the target, IRQ at the target, repeatedly
        sh      $t0, T2_MODE-IO($fp)
1:      lw      $t1, I_STAT-IO($fp)
        nop
        andi    $t1, $t1, 0x40
        beqz    $t1, 1b
        li      $t0, 0xFFBF
        sw      $t0, I_STAT-IO($fp)
        addiu   $a0, $a0, -1
        bnez    $a0, 1b
        nop
        jr      $ra
        nop

# Copies $a2 64-byte blocks of sound RAM from $a0 * 8 to RAM at $a1: transfers stopped, the
# address, transfer mode 3 (DMA read), then DMA 4 from the SPU in 16-word blocks. psx-spx waits
# for SPUSTAT bits 4-5 to show the mode; here they do at once, and under MAME they never do.
dma_read:
        li      $t0, CNT_PLAY
        sh      $t0, SPU_CNT-IO($fp)
        sh      $a0, SPU_TRANSFER-IO($fp)
        li      $t0, CNT_PLAY | 0x30
        sh      $t0, SPU_CNT-IO($fp)
        sw      $a1, D4_MADR-IO($fp)
        sll     $t0, $a2, 16
        ori     $t0, $t0, 16
        sw      $t0, D4_BCR-IO($fp)
        li      $t0, 0x01000200         # start, sync mode 1, to RAM
        sw      $t0, D4_CHCR-IO($fp)
2:      lw      $t0, D4_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, 2b
        nop
        li      $t0, CNT_PLAY
        jr      $ra
        sh      $t0, SPU_CNT-IO($fp)

        .align  2
# The blocks: byte 0 shift | filter << 4, byte 1 flags (1 loop end, 2 repeat, 4 loop start),
# then 28 nibbles, low first: a ramp 1, 2 ... 7, -7 ... -1, 0, 1 ... 7, -7 ... -2.
blocks: .byte   0x00, 0x04                      # A: filter 0, shift 0, loop start
        .byte   0x21, 0x43, 0x65, 0x97, 0xBA, 0xDC, 0xFE, 0x10, 0x32, 0x54, 0x76, 0xA9, 0xCB, 0xED
        .byte   0x12, 0x03                      # B: filter 1, shift 2, loop end + repeat
        .byte   0x21, 0x43, 0x65, 0x97, 0xBA, 0xDC, 0xFE, 0x10, 0x32, 0x54, 0x76, 0xA9, 0xCB, 0xED
        .byte   0x24, 0x01                      # C: filter 2, shift 4, loop end
        .byte   0x21, 0x43, 0x65, 0x97, 0xBA, 0xDC, 0xFE, 0x10, 0x32, 0x54, 0x76, 0xA9, 0xCB, 0xED
        .byte   0x4C, 0x00                      # D: filter 4, shift 12
        .byte   0x21, 0x43, 0x65, 0x97, 0xBA, 0xDC, 0xFE, 0x10, 0x32, 0x54, 0x76, 0xA9, 0xCB, 0xED
        .byte   0x00, 0x07                      # silent: loop start + end + repeat
        .space  14

# Voices 1-5: volume (L and R), pitch, start, ADSR1, ADSR2, LSAX
voices: .half   0x3FFF, 0x1000, BLOCK_A, ADSR1_LIN, ADSR2, SILENT     # 1
        .half   0x3FFF, 0x1000, BLOCK_A, ADSR1_LIN, ADSR2, SILENT     # 2: FM from voice 1
        .half   0x3FFF, 0x0800, BLOCK_C, ADSR1_EXP, ADSR2, SILENT     # 3
        .half   0x3FFF, 0x1000, SILENT, ADSR1_LIN, ADSR2, SILENT      # 4: noise
        .half   0x3FFF, 0x1000, BLOCK_D, ADSR1_LIN, ADSR2, SILENT     # 5: sweeps once playing

# 1DC0h-1DFEh: dAPF1, dAPF2, vIIR, vCOMB1-4, vWALL, vAPF1, vAPF2, mLSAME, mRSAME, mLCOMB1,
# mRCOMB1, mLCOMB2, mRCOMB2, dLSAME, dRSAME, mLDIFF, mRDIFF, mLCOMB3, mRCOMB3, mLCOMB4, mRCOMB4,
# dLDIFF, dRDIFF, mLAPF1, mRAPF1, mLAPF2, mRAPF2, vLIN, vRIN
reverb: .half   0x0010, 0x0008, 0x4000, 0x7FFF, 0, 0, 0, 0x2000
        .half   0x3000, 0x2000, 0x0040, 0x0240, 0x0038, 0x0238, 0, 0
        .half   0, 0, 0x0080, 0x0280, 0, 0, 0, 0
        .half   0, 0, 0x0100, 0x0300, 0x0140, 0x0340, 0x7FFF, 0x7FFF
