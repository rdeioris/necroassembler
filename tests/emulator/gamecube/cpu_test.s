# PLATFORM gamecube
# DRIVER dolphin
# SECONDS 2
# EXPECT $80100000 00 00 26 AC FF FF FF FF 00 00 00 01 00 00 00 64
# EXPECT $80100010 34 56 78 12 00 00 00 34 FF FF FF F0 00 00 00 1F
# EXPECT $80100020 00 00 00 0F 00 00 00 14 00 00 00 77 00 00 00 42
# EXPECT $80100030 BE EF 12 34 AC 26 00 00 FF FF BE EF 80 10 00 40
# EXPECT $80100040 00 00 00 55 40 58 00 00 40 0E 00 00 00 00 00 00
# EXPECT $80100050 00 00 00 03 40 70 00 00 40 70 00 00
#
# Runs on the Gekko in Dolphin and leaves results at $80100000.

        .set    OUT, 0x80100000

start:  lis     r31, OUT@ha
        addi    r31, r31, OUT@l

        # integer arithmetic
        li      r3, 100
        addi    r4, r3, -1              # 99
        mullw   r5, r3, r4              # 9900
        stw     r5, 0(r31)
        subf    r6, r3, r4              # 99 - 100
        stw     r6, 4(r31)
        li      r7, -1
        li      r8, 1
        addc    r9, r7, r8              # 0 with a carry
        li      r10, 0
        adde    r10, r10, r10           # 0 + 0 + carry
        stw     r10, 8(r31)
        divw    r11, r5, r4
        stw     r11, 12(r31)

        # logical operations, shifts and rotates
        lis     r3, 0x1234
        ori     r3, r3, 0x5678
        rlwinm  r4, r3, 8, 0xffffffff   # rotate left by 8
        stw     r4, 16(r31)
        extrwi  r5, r3, 8, 8            # second byte
        stw     r5, 20(r31)
        li      r6, -256
        srawi   r6, r6, 4
        stw     r6, 24(r31)
        cntlzw  r7, r8
        stw     r7, 28(r31)

        # loops on CR0 and on CTR
        li      r3, 5
        li      r4, 0
count:  addi    r4, r4, 3
        subic.  r3, r3, 1
        bne+    count
        stw     r4, 32(r31)
        li      r3, 10
        mtctr   r3
        li      r4, 0
ctr:    addi    r4, r4, 2
        bdnz    ctr
        stw     r4, 36(r31)

        # calls
        bl      func
        stw     r3, 40(r31)

        # CR fields and CR logic
        li      r3, 7
        li      r5, 0
        cmpwi   cr2, r3, 7
        bne-    cr2, crbad
        cmplwi  cr5, r3, 8
        bge     cr5, crbad
        crand   4*cr6+eq, 4*cr2+eq, 4*cr5+lt
        bf      4*cr6+eq, crbad
        li      r5, 0x42
crbad:  stw     r5, 44(r31)

        # bytes, halves, byte reversal, sign extension, update forms
        li      r3, 0xbeef - 0x10000
        sth     r3, 48(r31)
        li      r3, 0x12
        stb     r3, 50(r31)
        li      r3, 0x34
        stb     r3, 51(r31)
        lwz     r4, 0(r31)
        li      r9, 52
        stwbrx  r4, r31, r9
        lha     r5, 48(r31)
        stw     r5, 56(r31)
        addi    r29, r31, 60
        li      r3, 0x55
        stwu    r3, 4(r29)
        stw     r29, 60(r31)

        # floating point
        mfmsr   r3
        ori     r3, r3, 0x2000          # MSR[FP]
        mtmsr   r3
        isync
        lis     r30, consts@ha
        addi    r30, r30, consts@l
        lfs     f1, 0(r30)              # 1.5
        lfs     f2, 4(r30)              # 2.25
        fmuls   f3, f1, f2
        stfs    f3, 68(r31)
        fadd    f4, f1, f2
        stfd    f4, 72(r31)
        fctiwz  f5, f3
        li      r9, 80
        stfiwx  f5, r31, r9

        # paired singles
        mfspr   r3, HID2
        oris    r3, r3, 0xa000          # load/store quantized and paired singles enabled
        mtspr   HID2, r3
        li      r3, 0
        mtspr   GQR0, r3                # GQR0: plain floats
        isync
        psq_l   f6, 0(r30), 0, 0        # (1.5, 2.25)
        ps_merge10 f7, f6, f6           # (2.25, 1.5)
        ps_add  f8, f6, f7              # (3.75, 3.75)
        psq_st  f8, 84(r31), 0, 0

done:   b       done

func:   li      r3, 0x77
        blr

        .align  2
consts: .long   0x3fc00000, 0x40100000
