; Z80: the 68000 loads a small program into the sound CPU, which then plays a tune by itself.
; The Z80 program is written here as hand-assembled bytes (this source is 68000 code; the
; Z80 mnemonics are in the comments). It sleeps with HALT until the VDP's vertical blank
; interrupt (mode 1: RST $38), steps through the song and drives the PSG at $7F11 in its own
; address space. The 68000 only borrows the Z80's bus once a frame to read which step it is on.
;
;   necro -t genesis -o z80.bin examples/genesis/z80.s

PLANE_A         equ     $C000
PLANE_B         equ     $E000
SPRITES         equ     $F000
HSCROLL         equ     $F400

FONT_TILE       equ     1               ; tiles 1-59: font
STEP_TILE       equ     60              ; a box for the step display
PAL0            equ     $0000
PAL1            equ     $2000

Z80_STATUS      equ     $1F00           ; in Z80 RAM: the step being played

                rsset   RAM
frame_count     rs.w    1

                dc.l    $00FFFE00, start
                dcb.l   28, fault
                dc.l    vblank          ; $78: level 6, vertical blank
                dc.l    fault
                dcb.l   32, fault

                .cartridge
                .cartridge_title "NECROASSEMBLER Z80 EXAMPLE"

start:          move.w  #$2700,sr
                move.b  IO_VERSION,d0   ; TMSS: unlock the VDP on consoles that have it
                andi.b  #$0F,d0
                beq.s   .no_tmss
                move.l  #'SEGA',TMSS
.no_tmss:       lea     VDP_DATA,a5
                lea     VDP_CTRL,a6
                move.w  (a6),d0
                lea     vdp_registers(pc),a0
                moveq   #(vdp_registers_end-vdp_registers)/2-1,d1
.reg:           move.w  (a0)+,(a6)
                dbra    d1,.reg
                move.l  #$40000000,(a6)         ; clear VRAM, CRAM and VSRAM
                moveq   #0,d0
                move.w  #$10000/4-1,d1
.vram:          move.l  d0,(a5)
                dbra    d1,.vram
                move.l  #$40000010,(a6)
                moveq   #80/4-1,d1
.vsram:         move.l  d0,(a5)
                dbra    d1,.vsram
                move.l  #$C0000000,(a6)
                lea     palettes(pc),a0
                moveq   #64/2-1,d1
.pal:           move.l  (a0)+,(a5)
                dbra    d1,.pal
                move.w  #FONT_TILE*32,d0
                bsr     vram_write
                lea     font(pc),a0
                moveq   #FONT_CHARS-1,d7
                bsr     load_font
                lea     step_tile(pc),a0        ; STEP_TILE follows the font
                moveq   #8-1,d1
.tile:          move.l  (a0)+,(a5)
                dbra    d1,.tile
                lea     texts(pc),a1
.text:          move.w  (a1)+,d0
                beq.s   .texts_done
                bsr     print
                bra.s   .text
.texts_done:

; ---------------------------------------------------------------------------------------------
; Loading the Z80. Its RAM is at $A00000-$A01FFF for the 68000, byte accesses only, and only
; while the Z80 is off its bus: request the bus (Z80_BUSREQ = $100) and wait until reading
; bit 8 gives 0. Then copy, reset the Z80 (Z80_RESET = 0) so it starts again at $0000, and
; give the bus back: the Z80 runs the new program.
; ---------------------------------------------------------------------------------------------
                move.w  #$0100,Z80_BUSREQ
                move.w  #$0100,Z80_RESET
.grant:         btst    #0,Z80_BUSREQ
                bne.s   .grant

                lea     z80_code(pc),a0
                lea     Z80_RAM,a1
                move.w  #z80_end-z80_code-1,d1
.copy:          move.b  (a0)+,(a1)+
                dbra    d1,.copy
                lea     Z80_RAM+Z80_STATUS,a1   ; clear the variables
                moveq   #16-1,d1
.clear:         clr.b   (a1)+
                dbra    d1,.clear

                move.w  #$0000,Z80_RESET        ; hold reset a moment...
                moveq   #64,d1
.hold:          dbra    d1,.hold
                move.w  #$0100,Z80_RESET        ; ...release it
                move.w  #$0000,Z80_BUSREQ       ; and the bus: the Z80 starts at $0000

                clr.w   frame_count
                move.w  #$8174,(a6)             ; display on, vblank interrupt on
                move.w  #$2000,sr

; ---------------------------------------------------------------------------------------------
; Each frame the 68000 peeks at the Z80's step counter. Holding the bus stops the Z80 for
; those few microseconds; the music does not notice.
; ---------------------------------------------------------------------------------------------
main:           move.w  frame_count,d0
.wait:          cmp.w   frame_count,d0
                beq.s   .wait

                move.w  #$0100,Z80_BUSREQ
.grant:         btst    #0,Z80_BUSREQ
                bne.s   .grant
                moveq   #0,d7
                move.b  Z80_RAM+Z80_STATUS,d7   ; step 0-63
                move.w  #$0000,Z80_BUSREQ

; The step as two hex digits, then 16 boxes with the current one lit.
                move.w  #PLANE_A+(16*64+24)*2,d0
                bsr     vram_write
                move.w  d7,d0
                lsr.w   #4,d0
                bsr     hex_digit
                move.w  d7,d0
                bsr     hex_digit
                move.w  #PLANE_A+(19*64+4)*2,d0
                bsr     vram_write
                move.w  d7,d2
                andi.w  #15,d2                  ; step within the bar
                moveq   #0,d1
.box:           move.w  #PAL1+STEP_TILE,d0
                cmp.w   d1,d2
                bne.s   .off
                move.w  #PAL0+STEP_TILE,d0
.off:           move.w  d0,(a5)                 ; a box, then a gap
                move.w  #0,(a5)
                addq.w  #1,d1
                cmp.w   #16,d1
                bne.s   .box
                bra.s   main

hex_digit:      andi.w  #$F,d0                  ; d0 = 0-15: writes '0'-'9', 'A'-'F'
                cmp.w   #10,d0
                blo.s   .num
                addq.w  #'A'-'0'-10,d0
.num:           add.w   #FONT_TILE+'0'-32,d0
                move.w  d0,(a5)
                rts

; ---------------------------------------------------------------------------------------------
vram_write:     andi.l  #$FFFF,d0               ; d0.w = VRAM address: set a VRAM write
                lsl.l   #2,d0
                lsr.w   #2,d0
                swap    d0
                ori.l   #$40000000,d0
                move.l  d0,(a6)
                rts

; load_font: a0 = 1-bit font, d7 = characters - 1; set bits become colours 1-4, two rows each.
load_font:
.char:          moveq   #0,d6
.row:           move.b  (a0)+,d1
                move.w  d6,d3
                lsr.w   #1,d3
                addq.w  #1,d3
                moveq   #0,d2
                moveq   #8-1,d4
.pixel:         lsl.l   #4,d2
                add.b   d1,d1
                bcc.s   .clear
                or.b    d3,d2
.clear:         dbra    d4,.pixel
                move.l  d2,(a5)
                addq.w  #1,d6
                cmp.w   #8,d6
                bne.s   .row
                dbra    d7,.char
                rts

; print: a1 = zero-terminated text, d0 = VRAM address of the first cell (palette 0).
; Leaves a1 after the text, at an even address.
print:          bsr     vram_write
                moveq   #0,d0
.char:          move.b  (a1)+,d0
                beq.s   .done
                add.w   #FONT_TILE-32,d0
                move.w  d0,(a5)
                bra.s   .char
.done:          move.l  a1,d0
                addq.l  #1,d0
                andi.w  #$FFFE,d0
                move.l  d0,a1
                rts

vblank:         addq.w  #1,frame_count
                rte
fault:          bra.s   fault

; ---------------------------------------------------------------------------------------------
vdp_registers:  dc.w    $8004, $8134, $8230, $8334, $8407, $8578, $8600
                dc.w    $8700+$0F                       ; backdrop: palette 0, colour 15
                dc.w    $8AFF, $8B00, $8C81, $8D3D, $8E00, $8F02, $9001, $9100, $9200
vdp_registers_end:

palettes:       dc.w    $0000,$0EEE,$0AEE,$06CE,$02AE,$04EE,$028C,0,0,0,0,0,0,0,0,$0420
                dc.w    $0000,$0CA8,$0A86,$0864,$0642,$0642,$0420,0,0,0,0,0,0,0,0,0
                dcb.w   32,0

step_tile:      dc.l    $00000000
                dc.l    $05555550
                dc.l    $05555560
                dc.l    $05555560
                dc.l    $05555560
                dc.l    $05555560
                dc.l    $05666660
                dc.l    $00000000

texts:          dc.w    PLANE_A+(4*64+8)*2
                dc.b    "Z80: THE SOUND CPU PLAYS",0
                even
                dc.w    PLANE_A+(6*64+7)*2
                dc.b    "THIS TUNE ON ITS OWN, AND",0
                even
                dc.w    PLANE_A+(8*64+9)*2
                dc.b    "THE 68000 ONLY WATCHES",0
                even
                dc.w    PLANE_A+(16*64+13)*2
                dc.b    "Z80 STEP: $",0
                even
                dc.w    0

; =============================================================================================
; The Z80 program. Copied to Z80 address $0000, so a Z80 address is its offset from
; z80_code: ZW writes one as a little-endian word, ZJR a relative jump (JR) to a label.
; =============================================================================================
ZW              macro
                dc.b    <((\1)-z80_code),>((\1)-z80_code)
                endm
ZJR             macro                   ; ZJR opcode, label
zjr\@           dc.b    \1,((\2)-(zjr\@+2))&$FF
                endm

Z_PSG           equ     $7F11           ; the PSG in the Z80's address space
Z_TICK          equ     Z80_STATUS+1    ; frames left in this step
Z_STEP          equ     Z80_STATUS+2    ; the next step
Z_FRAMES        equ     Z80_STATUS+3    ; frame counter for the fades
Z_VOL0          equ     Z80_STATUS+4    ; channel volumes, 15 loudest .. 0 off
Z_VOL1          equ     Z80_STATUS+5
Z_STEP_FRAMES   equ     7

z80_code:       dc.b    $F3                     ;       di
                dc.b    $ED,$56                 ;       im 1        INT calls $0038
                dc.b    $31,<Z80_STATUS,>Z80_STATUS     ; ld sp,$1F00  stack below the variables
                dc.b    $C3                     ;       jp z_init
                ZW      z_init
z_pad:          dcb.b   $38-(z_pad-z80_code),0  ; up to $0038
z_irq:          dc.b    $FB                     ; $38:  ei          the interrupt only wakes
                dc.b    $C9                     ;       ret         the HALT below
z_init:         dc.b    $21,<Z_PSG,>Z_PSG       ;       ld hl,PSG
                dc.b    $36,$9F                 ;       ld (hl),$9F  channels 0-3 silent
                dc.b    $36,$BF                 ;       ld (hl),$BF
                dc.b    $36,$DF                 ;       ld (hl),$DF
                dc.b    $36,$FF                 ;       ld (hl),$FF
                dc.b    $3E,1                   ;       ld a,1
                dc.b    $32,<Z_TICK,>Z_TICK     ;       ld (tick),a  the first step at once
                dc.b    $FB                     ;       ei
z_loop:         dc.b    $76                     ; loop: halt        wait for the vertical blank
                dc.b    $CD                     ;       call z_frame
                ZW      z_frame
                ZJR     $18,z_loop              ;       jr loop

z_frame:        dc.b    $21,<Z_TICK,>Z_TICK     ; frame: ld hl,tick
                dc.b    $35                     ;       dec (hl)
                ZJR     $20,z_envelope          ;       jr nz,envelope
                dc.b    $36,Z_STEP_FRAMES       ;       ld (hl),STEP_FRAMES
                dc.b    $3A,<Z_STEP,>Z_STEP     ;       ld a,(step)
                dc.b    $32,<Z80_STATUS,>Z80_STATUS     ; ld (status),a  for the 68000
                dc.b    $5F                     ;       ld e,a
                dc.b    $16,0                   ;       ld d,0
                dc.b    $21                     ;       ld hl,z_melody
                ZW      z_melody
                dc.b    $19                     ;       add hl,de
                dc.b    $7E                     ;       ld a,(hl)
                dc.b    $B7                     ;       or a
                ZJR     $28,z_no_melody         ;       jr z,no_melody
                dc.b    $0E,$80                 ;       ld c,$80    latch: channel 0 tone
                dc.b    $CD                     ;       call z_tone
                ZW      z_tone
                dc.b    $3E,15                  ;       ld a,15
                dc.b    $32,<Z_VOL0,>Z_VOL0     ;       ld (vol0),a
z_no_melody:    dc.b    $21                     ;       ld hl,z_bass
                ZW      z_bass
                dc.b    $19                     ;       add hl,de
                dc.b    $7E                     ;       ld a,(hl)
                dc.b    $B7                     ;       or a
                ZJR     $28,z_no_bass           ;       jr z,no_bass
                dc.b    $0E,$A0                 ;       ld c,$A0    latch: channel 1 tone
                dc.b    $CD                     ;       call z_tone
                ZW      z_tone
                dc.b    $3E,13                  ;       ld a,13
                dc.b    $32,<Z_VOL1,>Z_VOL1     ;       ld (vol1),a
z_no_bass:      dc.b    $3A,<Z_STEP,>Z_STEP     ;       ld a,(step)
                dc.b    $3C                     ;       inc a
                dc.b    $E6,63                  ;       and 63
                dc.b    $32,<Z_STEP,>Z_STEP     ;       ld (step),a

; Fades: channel 0 loses a level every 2nd frame, channel 1 every 4th. A volume byte is
; $90 / $B0 + attenuation, and attenuation = 15 - level = level xor 15.
z_envelope:     dc.b    $21,<Z_FRAMES,>Z_FRAMES ; envelope: ld hl,frames
                dc.b    $34                     ;       inc (hl)
                dc.b    $46                     ;       ld b,(hl)
                dc.b    $CB,$40                 ;       bit 0,b
                ZJR     $20,z_keep0             ;       jr nz,keep0
                dc.b    $21,<Z_VOL0,>Z_VOL0     ;       ld hl,vol0
                dc.b    $7E                     ;       ld a,(hl)
                dc.b    $B7                     ;       or a
                ZJR     $28,z_keep0             ;       jr z,keep0
                dc.b    $35                     ;       dec (hl)
z_keep0:        dc.b    $78                     ; keep0: ld a,b
                dc.b    $E6,3                   ;       and 3
                ZJR     $20,z_keep1             ;       jr nz,keep1
                dc.b    $21,<Z_VOL1,>Z_VOL1     ;       ld hl,vol1
                dc.b    $7E                     ;       ld a,(hl)
                dc.b    $B7                     ;       or a
                ZJR     $28,z_keep1             ;       jr z,keep1
                dc.b    $35                     ;       dec (hl)
z_keep1:        dc.b    $3A,<Z_VOL0,>Z_VOL0     ; keep1: ld a,(vol0)
                dc.b    $EE,$9F                 ;       xor $9F     %1 00 1 vvvv
                dc.b    $32,<Z_PSG,>Z_PSG       ;       ld (PSG),a
                dc.b    $3A,<Z_VOL1,>Z_VOL1     ;       ld a,(vol1)
                dc.b    $EE,$BF                 ;       xor $BF     %1 01 1 vvvv
                dc.b    $32,<Z_PSG,>Z_PSG       ;       ld (PSG),a
                dc.b    $C9                     ;       ret

; tone: a = note number, c = latch bits. Writes %1cc0pppp, then the period's high 6 bits.
z_tone:         dc.b    $D5                     ; tone: push de
                dc.b    $87                     ;       add a,a
                dc.b    $5F                     ;       ld e,a
                dc.b    $16,0                   ;       ld d,0
                dc.b    $21                     ;       ld hl,z_periods-2
                ZW      z_periods-2
                dc.b    $19                     ;       add hl,de
                dc.b    $5E                     ;       ld e,(hl)
                dc.b    $23                     ;       inc hl
                dc.b    $56                     ;       ld d,(hl)   de = period
                dc.b    $7B                     ;       ld a,e
                dc.b    $E6,$0F                 ;       and $0F
                dc.b    $B1                     ;       or c
                dc.b    $32,<Z_PSG,>Z_PSG       ;       ld (PSG),a
                dc.b    $7B                     ;       ld a,e
                dc.b    $CB,$3A                 ;       srl d       de >> 4, four times
                dc.b    $1F                     ;       rra
                dc.b    $CB,$3A                 ;       srl d
                dc.b    $1F                     ;       rra
                dc.b    $CB,$3A                 ;       srl d
                dc.b    $1F                     ;       rra
                dc.b    $CB,$3A                 ;       srl d
                dc.b    $1F                     ;       rra
                dc.b    $32,<Z_PSG,>Z_PSG       ;       ld (PSG),a
                dc.b    $D1                     ;       pop de
                dc.b    $C9                     ;       ret

; Tone periods, little-endian for the Z80: A2 to C6 (3579545 / (32 x frequency)).
PERIODS         macro
                dc.b    <(\1),>(\1),<(\2),>(\2),<(\3),>(\3),<(\4),>(\4)
                endm
z_periods:      PERIODS 1017,960,906,855        ; A2 A#2 B2 C3
                PERIODS 807,762,719,679         ; C#3 D3 D#3 E3
                PERIODS 641,605,571,539         ; F3 F#3 G3 G#3
                PERIODS 508,480,453,428         ; A3 A#3 B3 C4
                PERIODS 404,381,360,339         ; C#4 D4 D#4 E4
                PERIODS 320,302,285,269         ; F4 F#4 G4 G#4
                PERIODS 254,240,226,214         ; A4 A#4 B4 C5
                PERIODS 202,190,180,170         ; C#5 D5 D#5 E5
                PERIODS 160,151,143,135         ; F5 F#5 G5 G#5
                PERIODS 127,120,113,107         ; A5 A#5 B5 C6

; Note numbers: the index in z_periods + 1.
A_2 equ 1
B_2 equ 3
C_3 equ 4
D_3 equ 6
E_3 equ 8
F_3 equ 9
G_3 equ 11
A_3 equ 13
C_4 equ 16
D_4 equ 18
E_4 equ 20
F_4 equ 21
G_4 equ 23
A_4 equ 25
B_4 equ 27
C_5 equ 28
D_5 equ 30
E_5 equ 32
F_5 equ 33
G_5 equ 35
A_5 equ 37
C_6 equ 40

; The song: 64 steps (A minor, F, C, G), melody on channel 0 and bass on channel 1.
z_melody:       dc.b    A_4,0,C_5,0,E_5,0,A_5,0,G_5,0,E_5,0,C_5,0,D_5,0
                dc.b    C_5,0,A_4,0,F_4,0,A_4,0,C_5,0,F_5,0,E_5,0,C_5,0
                dc.b    E_5,0,G_5,0,C_6,0,G_5,0,E_5,0,C_5,0,D_5,0,E_5,0
                dc.b    D_5,0,B_4,0,G_4,0,B_4,0,D_5,0,0,0,E_5,0,0,0
z_bass:         dc.b    A_2,0,0,0,A_2,0,A_3,0,E_3,0,0,0,A_2,0,0,0
                dc.b    F_3,0,0,0,F_3,0,F_3,0,C_4,0,0,0,F_3,0,0,0
                dc.b    C_3,0,0,0,C_3,0,C_4,0,G_3,0,0,0,C_3,0,0,0
                dc.b    G_3,0,0,0,G_3,0,G_3,0,D_3,0,0,0,B_2,0,0,0
z80_end:
                even

FONT_CHARS      equ     59
font:   dc.b    $00,$00,$00,$00,$00,$00,$00,$00,$18,$3C,$3C,$18,$18,$00,$18,$00    ;   !
        dc.b    $66,$66,$24,$00,$00,$00,$00,$00,$6C,$6C,$FE,$6C,$FE,$6C,$6C,$00    ; " #
        dc.b    $18,$3E,$60,$3C,$06,$7C,$18,$00,$00,$C6,$CC,$18,$30,$66,$C6,$00    ; $ %
        dc.b    $38,$6C,$38,$76,$DC,$CC,$76,$00,$18,$18,$30,$00,$00,$00,$00,$00    ; & '
        dc.b    $0C,$18,$30,$30,$30,$18,$0C,$00,$30,$18,$0C,$0C,$0C,$18,$30,$00    ; ( )
        dc.b    $00,$66,$3C,$FF,$3C,$66,$00,$00,$00,$18,$18,$7E,$18,$18,$00,$00    ; * +
        dc.b    $00,$00,$00,$00,$00,$18,$18,$30,$00,$00,$00,$7E,$00,$00,$00,$00    ; , -
        dc.b    $00,$00,$00,$00,$00,$18,$18,$00,$06,$0C,$18,$30,$60,$C0,$80,$00    ; . /
        dc.b    $38,$6C,$C6,$D6,$C6,$6C,$38,$00,$18,$38,$18,$18,$18,$18,$7E,$00    ; 0 1
        dc.b    $7C,$C6,$06,$1C,$30,$66,$FE,$00,$7C,$C6,$06,$3C,$06,$C6,$7C,$00    ; 2 3
        dc.b    $1C,$3C,$6C,$CC,$FE,$0C,$1E,$00,$FE,$C0,$C0,$FC,$06,$C6,$7C,$00    ; 4 5
        dc.b    $38,$60,$C0,$FC,$C6,$C6,$7C,$00,$FE,$C6,$0C,$18,$30,$30,$30,$00    ; 6 7
        dc.b    $7C,$C6,$C6,$7C,$C6,$C6,$7C,$00,$7C,$C6,$C6,$7E,$06,$0C,$78,$00    ; 8 9
        dc.b    $00,$18,$18,$00,$00,$18,$18,$00,$00,$18,$18,$00,$00,$18,$18,$30    ; : ;
        dc.b    $06,$0C,$18,$30,$18,$0C,$06,$00,$00,$00,$7E,$00,$00,$7E,$00,$00    ; < =
        dc.b    $60,$30,$18,$0C,$18,$30,$60,$00,$7C,$C6,$0C,$18,$18,$00,$18,$00    ; > ?
        dc.b    $7C,$C6,$DE,$DE,$DE,$C0,$78,$00,$38,$6C,$C6,$FE,$C6,$C6,$C6,$00    ; @ A
        dc.b    $FC,$66,$66,$7C,$66,$66,$FC,$00,$3C,$66,$C0,$C0,$C0,$66,$3C,$00    ; B C
        dc.b    $F8,$6C,$66,$66,$66,$6C,$F8,$00,$FE,$62,$68,$78,$68,$62,$FE,$00    ; D E
        dc.b    $FE,$62,$68,$78,$68,$60,$F0,$00,$3C,$66,$C0,$C0,$CE,$66,$3A,$00    ; F G
        dc.b    $C6,$C6,$C6,$FE,$C6,$C6,$C6,$00,$3C,$18,$18,$18,$18,$18,$3C,$00    ; H I
        dc.b    $1E,$0C,$0C,$0C,$CC,$CC,$78,$00,$E6,$66,$6C,$78,$6C,$66,$E6,$00    ; J K
        dc.b    $F0,$60,$60,$60,$62,$66,$FE,$00,$C6,$EE,$FE,$FE,$D6,$C6,$C6,$00    ; L M
        dc.b    $C6,$E6,$F6,$DE,$CE,$C6,$C6,$00,$7C,$C6,$C6,$C6,$C6,$C6,$7C,$00    ; N O
        dc.b    $FC,$66,$66,$7C,$60,$60,$F0,$00,$7C,$C6,$C6,$C6,$C6,$CE,$7C,$0E    ; P Q
        dc.b    $FC,$66,$66,$7C,$6C,$66,$E6,$00,$3C,$66,$30,$18,$0C,$66,$3C,$00    ; R S
        dc.b    $7E,$7E,$5A,$18,$18,$18,$3C,$00,$C6,$C6,$C6,$C6,$C6,$C6,$7C,$00    ; T U
        dc.b    $C6,$C6,$C6,$C6,$C6,$6C,$38,$00,$C6,$C6,$C6,$D6,$D6,$FE,$6C,$00    ; V W
        dc.b    $C6,$C6,$6C,$38,$6C,$C6,$C6,$00,$66,$66,$66,$3C,$18,$18,$3C,$00    ; X Y
        dc.b    $FE,$C6,$8C,$18,$32,$66,$FE,$00                                    ; Z
                even
