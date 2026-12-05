; PLATFORM snes
; DRIVER snes
; FRAMES 30
; BIOS spc700 snes_ipl.s snes/spc700.rom
; EXPECT $7E0000 46 55 55 AB CD 04 04
; EXPECT $7E0009 0C 00
; EXPECT $7E0010 DE AD C0 DE
; EXPECT $7E0022 EF BE
; EXPECT $7E0030 A8 03 37 5A
; EXPECT $7E003F 99
;
; The 65C816 in 8- and 16-bit modes, then SPC700 code uploaded through the boot ROM (our own,
; tests/emulator/support/snes_ipl.s): it runs on the sound CPU and answers through the ports.

        .cartridge
        .cartridge_title "NECRO CPU TEST"
        .cartridge_reset reset
        .cartridge_nmi reset
        .smart

RESULTS = $7E0000

reset:  sei
        clc
        xce                     ; native mode, 8-bit registers
        rep #$30                ; 16-bit A, X, Y
        ldx #$1FFF
        txs
        lda #0
        tcd

        ; 8-bit arithmetic
        sep #$20
        lda #$12
        clc
        adc #$34
        sta RESULTS             ; 46

        ; 16-bit arithmetic, xba, shifts
        rep #$20
        lda #$1234
        clc
        adc #$4321
        sta RESULTS+1           ; 5555
        lda #$ABCD
        xba
        sta RESULTS+3           ; CDAB
        lda #$0101
        asl a
        asl a
        sta RESULTS+5           ; 0404

        ; block move from the ROM to the work RAM
        ldx #table
        ldy #$0010
        lda #3
        mvn #^table, #$7E
        phk                     ; the data bank is $7E now
        plb

        ; stack relative operands through a long call
        lda #7
        pha
        lda #5
        pha
        jsl add_stack
        ply
        ply
        sta RESULTS+9           ; 000C

        ; indirect long: a 24-bit pointer on the direct page
        lda #$0020
        sta $80
        sep #$20
        lda #$7E
        sta $82
        rep #$20
        ldy #2
        lda #$BEEF
        sta [$80],y             ; $7E0022

        ; the sound CPU: upload its code to $0200 and start it
.ready: lda APUIO0
        cmp #$BBAA
        bne .ready
        lda #$0200
        sta APUIO2
        sep #$20
        lda #1
        sta APUIO1
        lda #$CC
        sta APUIO0
.kick:  cmp APUIO0
        bne .kick
        ldx #0
.byte:  lda spc_code,x
        sta APUIO1
        txa
        sta APUIO0
.ack:   cmp APUIO0
        bne .ack
        inx
        cpx #spc_size
        bne .byte
        rep #$20
        lda #$0200
        sta APUIO2
        sep #$20
        stz APUIO1              ; 0: run it
        txa
        inc a
        sta APUIO0
.done:  lda APUIO3
        cmp #$5A
        bne .done
        lda APUIO0
        sta RESULTS+$30         ; A8
        lda APUIO1
        sta RESULTS+$31         ; 03
        lda APUIO2
        sta RESULTS+$32         ; 37
        lda APUIO3
        sta RESULTS+$33         ; 5A

        lda #$99
        sta RESULTS+$3F
forever:
        bra forever

add_stack:
        lda 4,s                 ; the last value pushed, after the 3-byte return address
        clc
        adc 6,s
        rtl

table:  .db $DE, $AD, $C0, $DE

; the sound CPU's program, assembled for $0200 where it is copied
spc_code:
        .spc700
        .logical $0200
        mov a, #$12
        mov y, #$34
        mul ya                  ; $03A8
        mov $F4, a
        mov $F5, y
        mov a, #0               ; 10 + 9 + ... + 1
        mov x, #10
.sum:   mov $10, x
        clrc
        adc a, $10
        dec x
        bne .sum
        mov $F6, a
        mov $F7, #$5A           ; done
.stop:  bra .stop
        .endlogical
        .p816
spc_end:
spc_size = spc_end - spc_code
