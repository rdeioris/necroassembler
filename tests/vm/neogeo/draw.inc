; What the test programs that draw share: palettes, a table of sprites, and the tiles of digits.bmp (tile
; n + 1 shows the number n: grey, its top row red, its left column green, the digits white, the corner at the
; bottom right transparent; tile 0 is empty).
;
; `sprite number, x, line, tiles, shrink, first tile, attributes` is a table's line; shrink is SCB2's word,
; tiles CHAINED for one chained to the sprite before it, which has as many tiles as COLUMN says.

CHAINED         equ     $40

sprite          macro
                dc.w    \1,\2,\3,\4,\5,\6,\7
                endm

; Palettes 1 to 3: grey, blue and yellow tiles. The backdrop is dark blue.
palettes        lea     .colours(pc),a0
                lea     PALETTES+$20,a1
                moveq   #3*16-1,d0
.copy           move.w  (a0)+,(a1)+
                dbra    d0,.copy
                move.w  #$0004,BACKDROP
                rts
.colours        dc.w    $8000,$0888,$0F00,$00F0,$8000,$8000,$8000,$8000
                dc.w    $8000,$8000,$8000,$8000,$8000,$8000,$8000,$7FFF
                dc.w    $8000,$044C,$0F00,$00F0,$8000,$8000,$8000,$8000
                dc.w    $8000,$8000,$8000,$8000,$8000,$8000,$8000,$7FFF
                dc.w    $8000,$0AA2,$0F00,$00F0,$8000,$8000,$8000,$8000
                dc.w    $8000,$8000,$8000,$8000,$8000,$8000,$8000,$0000

; Draws the table at a0, which ends with a 0.
sprites         move.w  #$200,REG_VRAMMOD
                lea     REG_VRAMRW,a1
.next           move.w  (a0)+,d0                ; the sprite's number
                beq.s   .done
                move.w  d0,d1
                add.w   #SCB2,d1
                move.w  d1,REG_VRAMADDR
                movem.w (a0)+,d2-d7             ; X, line, tiles, shrink, tile, attributes
                move.w  d5,(a1)
                and.w   #CHAINED|$3F,d4
                move.w  #496,d5
                sub.w   d3,d5
                lsl.w   #7,d5
                or.w    d4,d5
                move.w  d5,(a1)
                lsl.w   #7,d2
                nop
                move.w  d2,(a1)
                lsl.w   #6,d0                   ; its column of tiles, one after the other
                move.w  #1,REG_VRAMMOD
                move.w  d0,REG_VRAMADDR
                moveq   #32-1,d1
.tile           move.w  d6,(a1)
                addq.w  #1,d6
                nop
                move.w  d7,(a1)
                dbra    d1,.tile
                move.w  #$200,REG_VRAMMOD
                move.b  d0,REG_DIPSW
                bra.s   .next
.done           rts

; Three whole frames, so that the last is the scene's.
shown           moveq   #3-1,d2
.frame          move.w  #$100,d0
                bsr.w   wait_raster
                move.w  #$1F8,d0
                bsr.w   wait_raster
                dbra    d2,.frame
                rts

                .crom
                .fill   128
                .tiles  "digits.bmp"
                .prom
