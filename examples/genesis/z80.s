; Z80: the 68000 loads a small program into the sound CPU, which then plays a tune by itself.
; The Z80 program is in z80_sound.s, written in Z80 code. It sleeps with HALT until the VDP's vertical blank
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
; The Z80 program, in a source file of its own: .z80 assembles it for the Z80, for its address
; $0000, and puts the bytes here. The two files share their symbols: Z80_STATUS above is the
; address both use.
; =============================================================================================
z80_code:       .z80    "z80_sound.s"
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
