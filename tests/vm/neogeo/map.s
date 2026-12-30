; The 68000's memory map: the ROM and its banks, the vectors' two places, work RAM, the system ROM and backup
; RAM, with their mirrors. (The bank's register is all of $200000-$2FFFFF, but MAME has it at $2FFFF0 on.) The Rust test runs it on both models.

                include "test.inc"

test            move.w  #$1234,$100020          ; work RAM repeats every 64 KB
                expect_w #$1234,$1F0020
                move.b  #$56,$1A0021
                expect_w #$1256,$100020
                move.b  #$78,$100020
                expect_w #$7856,$100020
                move.l  #$89ABCDEF,$10001E
                expect_w #$CDEF,$100020

                move.w  #0,mark                 ; ROM ignores writes
                expect_w #$CAFE,mark

                move.w  #0,$2FFFF0              ; the banks: $200000 is the second MB of the P ROM
                expect_l #"BNK1",$200010
                move.w  #1,$2FFFF0
                expect_l #"BNK2",$200010
                move.b  #0,$2FFFFF              ; an odd byte chooses too
                expect_l #"BNK1",$200010

                move.l  $64,d0                  ; vector 25: the cartridge's, then the system ROM's
                expect_l #vblank,d0
                move.b  d0,REG_SWPBIOS
                move.l  $64,d0
                expect_l $C00064,d0
                expect_w #$CAFE,mark            ; only the first 128 bytes change
                move.b  d0,REG_SWPROM
                expect_l #vblank,$64

                expect_l $C00404,$C20404        ; the system ROM repeats every 128 KB
                expect_l $C00404,$CE0404

                tst.b   BIOS_MVS_FLAG
                beq.w   pass
                move.w  $D00100,d0              ; backup RAM: the MVS's, locked until told
                move.w  #$5A5A,$D00100
                expect_w d0,$D00100
                move.b  d0,REG_SRAMUNLOCK
                move.w  #$5A5A,$D00100
                expect_w #$5A5A,$D00100
                move.b  #$A5,$D10101
                expect_w #$5AA5,$D00100
                move.b  d0,REG_SRAMLOCK
                move.w  #0,$D00100
                expect_w #$5AA5,$D00100
                bra.w   pass

mark            dc.w    $CAFE

                .prom 1
                .fill   $10
                dc.b    "BNK1"
                .prom 2
                .fill   $10
                dc.b    "BNK2"
