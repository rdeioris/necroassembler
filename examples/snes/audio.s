; Audio: a tune in two voices, played by the SPC700 sound CPU through its DSP.
; The sound CPU's program is SPC700 code in this same source: the 65C816 uploads it through the
; sound CPU's boot ROM, then it runs on its own. It sets up the DSP, points it at two tiny
; looping BRR samples (a square wave and a triangle wave, 16 samples each), and plays the song
; from tables, timed by the SPC700's timer 0: a key off, then a new pitch and a key on for each
; note. It reports the step it is playing on port 0, which the 65C816 shows on the screen.
;
;   necro -t snes -o audio.sfc examples/snes/audio.s

        .cartridge
        .cartridge_title "AUDIO"
        .cartridge_reset reset
        .cartridge_nmi nmi
        .smart

BG3_TILES = $2000               ; VRAM word addresses
BG3_MAP   = $5C00
LEAD_ROW  = 11                  ; the rows where the song is written out
BASS_ROW  = 14

.macro rgb r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r)
.endmacro

attr    = $00                   ; direct page
shown   = $02                   ; the step lit on the screen

reset:  sei
        clc
        xce                     ; native mode
        rep #$38
        ldx #$1FFF
        txs
        lda #$0000
        tcd
        sep #$20
        lda #$80                ; forced blank
        sta INIDISP
        stz NMITIMEN
        phk
        plb
        jsr upload_spc          ; the music starts straight away
        jsr clear_ppu

        lda #$09                ; mode 1, background 3 only
        sta BGMODE
        lda #BG3_MAP >> 8
        sta BG3SC
        lda #BG3_TILES >> 12
        sta BG34NBA
        lda #%00000100
        sta TM
        stz CGADD
        ldx #bg_colors
        ldy #bg_colors_end - bg_colors
        jsr copy_cgram

        rep #$20
        lda #BG3_TILES + 8      ; the font from tile 1: tile 0 stays transparent
        jsr load_font
        sep #$20
        lda #$20
        sta attr
        rep #$20
        ldx #title
        lda #BG3_MAP + 3*32 + 4
        jsr print
        rep #$20
        ldx #info
        lda #BG3_MAP + 6*32 + 2
        jsr print
        rep #$20
        ldx #name
        lda #BG3_MAP + 20*32 + 4
        jsr print

        ; the song's notes across the screen, one column a step, from the sound CPU's tables
        rep #$20
        lda #BG3_MAP + LEAD_ROW*32
        sta VMADDL
        ldy #lead - spc_start + spc_code ; the table's place in the ROM
        jsr show_notes
        rep #$20
        lda #BG3_MAP + BASS_ROW*32
        sta VMADDL
        ldy #bass - spc_start + spc_code
        jsr show_notes

        rep #$20
        stz shown               ; a word: X is loaded from it
        sep #$20
        lda #$24
        sta attr
        ldx #0
        jsr light
        lda #$80                ; the NMI in every vertical blank
        sta NMITIMEN
        lda #$0F
        sta INIDISP

main:   wai
        sep #$20
        rep #$10
        lda APUIO0              ; what the sound CPU wrote to its port 0: the step
        cmp #32
        bcs main
        cmp shown
        beq main
        pha
        lda #$20                ; the old step back to palette 0
        sta attr
        ldx shown
        jsr light
        pla
        sta shown
        lda #$24                ; the new one in palette 1
        sta attr
        ldx shown
        jsr light
        bra main

nmi:    bit RDNMI               ; acknowledge; the work is done in the main loop
        rti

; X = a step (column): its two cells to the colours in attr
light:  rep #$30
        txa
        clc
        adc #BG3_MAP + LEAD_ROW*32
        sta VMADDL
        sep #$20
        lda attr
        sta VMDATAH             ; only the high byte: the attributes
        rep #$20
        txa
        clc
        adc #BG3_MAP + BASS_ROW*32
        sta VMADDL
        sep #$20
        lda attr
        sta VMDATAH
        rts

; Y = 32 notes: their names, to the tilemap at the address already set
show_notes:
        sep #$20
        rep #$10
        ldx #32
.note:  phx
        lda a:0,y
        rep #$20
        and #$00FF
        tax
        sep #$20
        lda note_names,x
        sec
        sbc #31
        sta VMDATAL
        lda #$20
        sta VMDATAH
        plx
        iny
        dex
        bne .note
        rts

; The sound CPU's program, through its boot ROM: it shows $BBAA on ports 0-1 when ready, then
; takes a destination address, the bytes one at a time (each one acknowledged by echoing its
; index on port 0) and finally the address to jump to.
upload_spc:
        rep #$30
.ready: lda APUIO0
        cmp #$BBAA
        bne .ready
        lda #spc_start          ; where the bytes go in the sound RAM
        sta APUIO2
        sep #$20
        lda #1                  ; not 0: a block of data follows
        sta APUIO1
        lda #$CC                ; the "start" command
        sta APUIO0
.kick:  cmp APUIO0
        bne .kick
        ldx #$0000
.byte:  lda spc_code,x          ; byte n on port 1, n (low 8 bits) on port 0
        sta APUIO1
        txa
        sta APUIO0
.ack:   cmp APUIO0              ; wait for the echo
        bne .ack
        inx
        cpx #spc_size
        bne .byte
        rep #$20
        lda #spc_main           ; the program's entry point
        sta APUIO2
        sep #$20
        stz APUIO1              ; 0: no more data, jump
        txa
        inc a                   ; anything above the last index
        inc a
        sta APUIO0
.run:   cmp APUIO0
        bne .run
        rts

; Every PPU register to 0, then the VRAM and the colours cleared
clear_ppu:
        sep #$20
        rep #$10
        ldx #$0000
.regs:  stz OBSEL,x             ; $2101-$2133, twice for the registers that take two writes
        stz OBSEL,x
        inx
        cpx #SETINI - OBSEL + 1
        bne .regs
        lda #$80                ; the VRAM address advances after each write to VMDATAH
        sta VMAIN
        ldx #$0000
        stx VMADDL
        lda #$09                ; DMA from a fixed address, to VMDATAL and VMDATAH in turn
        sta DMAP0
        lda #<VMDATAL
        sta BBAD0
        ldx #zero
        stx A1T0L
        stz A1B0
        ldx #$0000              ; 0 bytes means 65536
        stx DAS0L
        lda #$01
        sta MDMAEN
        stz CGADD               ; the 512 bytes of colour RAM
        lda #$08
        sta DMAP0
        lda #<CGDATA
        sta BBAD0
        ldx #512
        stx DAS0L
        lda #$01
        sta MDMAEN
        rts

; X = source, Y = byte count: to the colour RAM from the colour in CGADD
copy_cgram:
        sep #$20
        rep #$10
.b:     lda a:0,x
        sta CGDATA
        inx
        dey
        bne .b
        rts

; A = VRAM word address: the font as 4-colour tiles. Each row goes to plane 0 and $FF to
; plane 1: the letters take colour 3 and the rest of the cell colour 2.
load_font:
        rep #$30
        sta VMADDL
        sep #$20
        ldx #$0000
.row:   lda font,x
        sta VMDATAL
        lda #$FF
        sta VMDATAH
        inx
        cpx #font_end - font
        bne .row
        rts

; X = a zero-terminated string, A = the tilemap word address of its first character
print:  rep #$30
        sta VMADDL
        sep #$20
.ch:    lda a:0,x
        beq .done
        sec
        sbc #31                 ; character n is tile n - 31
        sta VMDATAL
        lda attr
        sta VMDATAH
        inx
        bra .ch
.done:  rts

zero:   .dw 0
note_names:
        .db "-CDEFGGC"          ; by note number (0: the note before goes on)
title:  .db " SOUND: SPC700 AND DSP ", 0
info:   .db " SQUARE LEAD, TRIANGLE BASS ", 0
name:   .db " ODE TO JOY (BEETHOVEN) ", 0

bg_colors:
        rgb 3, 2, 6             ; 0: backdrop
        .fill 2
        rgb 8, 6, 12            ; 2: a cell, palette 0
        rgb 22, 20, 26          ; 3: its letter
        rgb 0, 0, 0
        .fill 2
        rgb 31, 26, 4           ; 6: palette 1: the step playing
        rgb 4, 2, 0
bg_colors_end:

; ------------------------------------------------------------------------------ SPC700
; Assembled for $0200 of the sound RAM, where the boot ROM copies it. The DSP is reached
; through two of the SPC700's I/O registers: $F2 selects a DSP register, $F3 reads or writes it.

TICKS   = 12                    ; timer ticks (50 a second) a step
tick    = $10                   ; the sound CPU's direct page
step    = $11
new     = $12                   ; the voices with a new note in this step

spc_code:
        .spc700
        .logical $0200
spc_start:
; The sample directory (DSP register DIR = $02: at $0200): for each sample number, the address
; of its first BRR block and the address to loop back to.
        .dw square, square, triangle, triangle
; BRR: blocks of 9 bytes, a header and 16 samples of 4 bits. Header $C3: bits 7-4 the range
; (each 4-bit sample is shifted left 12, then right 1), bits 3-2 filter 0 (the samples as they
; are), bit 1 loop, bit 0 the last block. One block makes one cycle of the wave.
square:   .db $C3, $55, $55, $55, $55, $BB, $BB, $BB, $BB ; +5 eight times, -5 eight times
triangle: .db $C3, $02, $46, $64, $20, $0E, $CA, $AC, $E0 ; 0 2 4 6 6 4 2 0 0 -2 -4 -6 ...

; DSP registers: (register, value)
dsp_init:
        .db $6C, $20            ; FLG: out of reset, not muted, echo writes off
        .db $0C, $60, $1C, $60  ; main volume, left and right
        .db $2C, 0, $3C, 0      ; no echo
        .db $4D, 0              ; EON: no voice through the echo
        .db $3D, 0              ; NON: no noise
        .db $2D, 0              ; PMON: no pitch modulation
        .db $5D, spc_start >> 8 ; DIR: the sample directory's page
        .db $5C, 0              ; KOFF: nothing released
        ; voice 0 ($00-$09): the lead. Volume left and right, sample 0, ADSR on: attack at
        ; once, decay to 5/8 and fade slowly (ADSR1 = enable, decay, attack; ADSR2 = level, rate)
        .db $00, $40, $01, $40, $04, 0, $05, $AF, $06, $8C, $07, 0
        ; voice 1 ($10-$19): the bass, sample 1, held longer
        .db $10, $50, $11, $50, $14, 1, $15, $8F, $16, $EA, $17, 0
dsp_init_end:

spc_main:
        mov x, #0
.dsp:   mov a, !dsp_init+x      ; "!" marks an absolute address
        mov $F2, a
        inc x
        mov a, !dsp_init+x
        mov $F3, a
        inc x
        cmp x, #dsp_init_end - dsp_init
        bne .dsp
        mov tick, #0
        mov step, #0
        mov $FA, #160           ; timer 0: 8000 Hz / 160 = 50 ticks a second
        mov $F1, #$01           ; start timer 0 (and hide the boot ROM)
.loop:  mov a, $FD              ; timer 0's counter: the ticks since the last read
        beq .loop
        call do_tick
        bra .loop

; tick 0 of a step: key off the voices that get a new note; tick 1: their pitch, key on
do_tick:
        mov a, tick
        bne .tick1
        mov new, #0
        mov y, step
        mov a, !lead+y
        beq .bass
        or new, #1
.bass:  mov a, !bass+y
        beq .koff
        or new, #2
.koff:  mov $F2, #$5C           ; KOFF: release them (a short fade)
        mov $F3, new
        bra .next
.tick1: cmp a, #1
        bne .next
        mov $F2, #$5C           ; KOFF back to 0, or the key on would not take
        mov $F3, #0
        mov y, step
        mov a, !lead+y
        beq .b
        mov x, #$00             ; voice 0's registers
        call set_pitch
.b:     mov y, step
        mov a, !bass+y
        beq .kon
        mov x, #$10             ; voice 1's
        call set_pitch
.kon:   mov $F2, #$4C           ; KON: start them from the beginning of their sample
        mov $F3, new
        mov $F4, step           ; port 0: the step, for the 65C816
.next:  inc tick
        cmp tick, #TICKS
        bne .done
        mov tick, #0
        inc step
        and step, #31
.done:  ret

; A = a note number, X = the voice's first DSP register: its pitch, in registers 2 and 3
set_pitch:
        asl a
        mov y, a
        mov a, x
        or a, #2
        mov $F2, a
        mov a, !pitches+y
        mov $F3, a
        inc $F2
        mov a, !pitches+1+y
        mov $F3, a
        ret

; The pitch is a 14-bit step through the sample: $1000 plays it at 32000 samples a second.
; A 16-sample wave sounds at 2000 Hz there, so the pitch for f Hz is f * 4096 / 2000.
pitches:
        .dw 0
        .dw $0430, $04B3, $0546, $0596, $0646 ; 1-5: C5 D5 E5 F5 G5
        .dw $00C9, $010C                      ; 6-7: G2 C3
C5 = 1
D5 = 2
E5 = 3
F5 = 4
G5 = 5
G2 = 6
C3 = 7

; a note number per step (0: the note before goes on)
lead:   .db E5, E5, F5, G5, G5, F5, E5, D5, C5, C5, D5, E5, E5, 0, D5, 0
        .db E5, E5, F5, G5, G5, F5, E5, D5, C5, C5, D5, E5, D5, 0, C5, 0
bass:   .db C3, 0, 0, 0, G2, 0, 0, 0, C3, 0, 0, 0, G2, 0, 0, 0
        .db C3, 0, 0, 0, G2, 0, 0, 0, C3, 0, G2, 0, C3, 0, 0, 0
        .endlogical
        .p816
spc_end:
spc_size = spc_end - spc_code

; a 5x7 font in 8x8 cells, ASCII 32 to 90, one byte per row (bit 7 is the left pixel)
font:
        .db $00, $00, $00, $00, $00, $00, $00, $00, $10, $10, $10, $10, $10, $00, $10, $00  ;  !
        .db $28, $28, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00  ; "#
        .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00  ; $%
        .db $00, $00, $00, $00, $00, $00, $00, $00, $10, $10, $20, $00, $00, $00, $00, $00  ; &'
        .db $08, $10, $20, $20, $20, $10, $08, $00, $20, $10, $08, $08, $08, $10, $20, $00  ; ()
        .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $10, $10, $7C, $10, $10, $00, $00  ; *+
        .db $00, $00, $00, $00, $30, $10, $20, $00, $00, $00, $00, $7C, $00, $00, $00, $00  ; ,-
        .db $00, $00, $00, $00, $00, $30, $30, $00, $00, $04, $08, $10, $20, $40, $00, $00  ; ./
        .db $38, $44, $4C, $54, $64, $44, $38, $00, $10, $30, $10, $10, $10, $10, $38, $00  ; 01
        .db $38, $44, $04, $08, $10, $20, $7C, $00, $7C, $08, $10, $08, $04, $44, $38, $00  ; 23
        .db $08, $18, $28, $48, $7C, $08, $08, $00, $7C, $40, $78, $04, $04, $44, $38, $00  ; 45
        .db $18, $20, $40, $78, $44, $44, $38, $00, $7C, $04, $08, $10, $20, $20, $20, $00  ; 67
        .db $38, $44, $44, $38, $44, $44, $38, $00, $38, $44, $44, $3C, $04, $08, $30, $00  ; 89
        .db $00, $30, $30, $00, $30, $30, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00  ; :;
        .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $7C, $00, $7C, $00, $00, $00  ; <=
        .db $00, $00, $00, $00, $00, $00, $00, $00, $38, $44, $04, $08, $10, $00, $10, $00  ; >?
        .db $00, $00, $00, $00, $00, $00, $00, $00, $38, $44, $44, $7C, $44, $44, $44, $00  ; @A
        .db $78, $44, $44, $78, $44, $44, $78, $00, $38, $44, $40, $40, $40, $44, $38, $00  ; BC
        .db $78, $44, $44, $44, $44, $44, $78, $00, $7C, $40, $40, $78, $40, $40, $7C, $00  ; DE
        .db $7C, $40, $40, $78, $40, $40, $40, $00, $38, $44, $40, $5C, $44, $44, $3C, $00  ; FG
        .db $44, $44, $44, $7C, $44, $44, $44, $00, $38, $10, $10, $10, $10, $10, $38, $00  ; HI
        .db $1C, $08, $08, $08, $08, $48, $30, $00, $44, $48, $50, $60, $50, $48, $44, $00  ; JK
        .db $40, $40, $40, $40, $40, $40, $7C, $00, $44, $6C, $54, $54, $44, $44, $44, $00  ; LM
        .db $44, $44, $64, $54, $4C, $44, $44, $00, $38, $44, $44, $44, $44, $44, $38, $00  ; NO
        .db $78, $44, $44, $78, $40, $40, $40, $00, $38, $44, $44, $44, $54, $48, $34, $00  ; PQ
        .db $78, $44, $44, $78, $50, $48, $44, $00, $3C, $40, $40, $38, $04, $04, $78, $00  ; RS
        .db $7C, $10, $10, $10, $10, $10, $10, $00, $44, $44, $44, $44, $44, $44, $38, $00  ; TU
        .db $44, $44, $44, $44, $44, $28, $10, $00, $44, $44, $44, $54, $54, $54, $28, $00  ; VW
        .db $44, $44, $28, $10, $28, $44, $44, $00, $44, $44, $28, $10, $10, $10, $10, $00  ; XY
        .db $7C, $04, $08, $10, $20, $40, $7C, $00                                          ; Z
font_end:
