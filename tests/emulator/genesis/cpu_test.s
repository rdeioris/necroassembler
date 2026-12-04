; PLATFORM genesis
; DRIVER genesis
; FRAMES 30
; EXPECT $FF0000 29 B1 00 01 0D F0 00 04 02 B3 06 33 FF 42 34 56 78 12 42
; EXPECT $FF0020 4E 45 43 52 4F 00
;
; 68000 self-test on the Mega Drive: results are written to work RAM at $FF0000.

        dc.l    $00FFFE00, start        ; initial stack, entry point
        dcb.l   62, exception           ; the other vectors
        .cartridge
        .cartridge_title "NECROASSEMBLER CPU TEST"

start:
        move.w  #$2700,sr
        lea     RAM,a5

        ; CRC-16/CCITT of "123456789" = $29B1
        lea     text(pc),a0
        moveq   #9-1,d7
        move.w  #$FFFF,d0
.byte:  move.b  (a0)+,d1
        lsl.w   #8,d1
        eor.w   d1,d0
        moveq   #7,d2
.bit:   add.w   d0,d0
        bcc.s   .nox
        eor.w   #$1021,d0
.nox:   dbra    d2,.bit
        dbra    d7,.byte
        move.w  d0,(a5)                 ; 29 B1

        ; 1234 * 56 = 69104, / 100 = 691 remainder 4
        move.w  #1234,d0
        mulu    #56,d0
        move.l  d0,2(a5)                ; 00 01 0D F0
        divu    #100,d0
        move.l  d0,6(a5)                ; 00 04 02 B3

        ; MOVEM through the stack
        moveq   #1,d1
        moveq   #2,d2
        moveq   #3,d3
        movem.l d1-d3,-(sp)
        moveq   #0,d1
        moveq   #0,d2
        moveq   #0,d3
        movem.l (sp)+,d1-d3
        add.l   d2,d1
        add.l   d3,d1
        move.b  d1,10(a5)               ; 06

        ; PC-relative indexed table read
        moveq   #2,d0
        add.w   d0,d0
        move.w  table(pc,d0.w),d1
        move.b  d1,11(a5)               ; 33

        ; bit operations and Scc
        moveq   #0,d0
        bset    #5,d0
        btst    #5,d0
        sne     d1
        move.b  d1,12(a5)               ; FF

        ; BCD: $19 + $23 = $42
        moveq   #$19,d0
        moveq   #$23,d1
        move.w  #0,ccr
        abcd    d1,d0
        move.b  d0,13(a5)               ; 42

        ; SWAP and rotate
        move.l  #$12345678,d0
        swap    d0
        ror.l   #8,d0
        move.l  d0,14(a5)               ; 34 56 78 12

        bsr.s   sub
        move.b  d0,18(a5)               ; 42

        ; string copy
        lea     text2(pc),a0
        lea     32(a5),a1
.copy:  move.b  (a0)+,(a1)+
        bne.s   .copy

done:   bra.s   done

sub:    moveq   #$42,d0
        rts

exception:
        bra.s   exception

table:  dc.w    $11, $22, $33, $44
text:   dc.b    "123456789"
text2:  dc.b    "NECRO", 0
        even
