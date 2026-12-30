; Shrink: three badges come close and go away, drawn by the video chip at every size.
; The Neo Geo's sprites only get smaller, never larger: SCB2 has the width of a column, 1 to 16 pixels, and
; its height in 256ths. A chain closes up by itself as its columns narrow, so a badge of four columns needs
; each column's width and the first one's position.
;
;   necro -t neogeo -o shrink.neo examples/neogeo/shrink.s

BADGES          equ     3
COLUMNS         equ     4
ROWS            equ     4
FIRST           equ     1                       ; sprites 1-12
CHAINED         equ     $40

frames          equ     RAMSTART

                dc.l    $10F300, $C00402        ; the stack, and the system ROM's start
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge start
                .cartridge_name "SHRINK"

start:          lea     palette(pc),a0
                lea     PALETTES+1*32,a1
                moveq   #16-1,d0
.colour:        move.w  (a0)+,(a1)+
                dbra    d0,.colour
                move.w  #$0203,BACKDROP

; The tiles: the image's row by row, a sprite's down its column.
                move.w  #1,REG_VRAMMOD
                lea     REG_VRAMRW,a1
                moveq   #0,d3                   ; d3: the column, of all the badges'
.column:        move.w  d3,d0
                add.w   #FIRST,d0
                move.w  d0,d1
                lsl.w   #6,d0
                move.w  d0,REG_VRAMADDR
                move.w  d3,d0
                and.w   #COLUMNS-1,d0
                add.w   #badge_tiles>>7,d0
                moveq   #ROWS-1,d2
.tile:          move.w  d0,(a1)
                addq.w  #COLUMNS,d0
                nop
                move.w  #1<<8,(a1)              ; palette 1
                dbra    d2,.tile
                add.w   #SCB3,d1                ; every column is chained but a badge's first,
                move.w  d1,REG_VRAMADDR         ; which the blank writes
                move.w  #CHAINED,(a1)
                addq.w  #1,d3
                cmp.w   #BADGES*COLUMNS,d3
                bne.s   .column
                move.w  #$2000,sr
.forever:       stop    #$2000
                bra.s   .forever

vblank:         move.w  #4,REG_IRQACK
                move.b  d0,REG_DIPSW
                addq.w  #1,frames
                lea     REG_VRAMRW,a1
                moveq   #BADGES-1,d7
                move.w  #FIRST,d6               ; d6: the badge's first sprite
                move.w  frames,d5
                add.w   d5,d5                   ; d5: where the badge is in its journey, 0-511
.badge:         move.w  d5,d0
                and.w   #511,d0
                cmp.w   #256,d0
                bcs.s   .near
                eor.w   #511,d0                 ; back from 255 to 0
.near:          move.w  d0,d4                   ; d4: its height, 0-255
                lsr.w   #4,d0                   ; d0: a column's width less one, 0-15
                move.w  d0,d3
                lsl.w   #8,d0
                or.b    d4,d0
                move.w  #1,REG_VRAMMOD
                move.w  d6,d1
                add.w   #SCB2,d1
                move.w  d1,REG_VRAMADDR
                move.w  d0,(a1)                 ; the four columns alike
                nop
                move.w  d0,(a1)
                nop
                move.w  d0,(a1)
                nop
                move.w  d0,(a1)

                move.w  #$200,REG_VRAMMOD
                add.w   #SCB3-SCB2,d1
                move.w  d1,REG_VRAMADDR
                addq.w  #1,d4                   ; its lines: ROWS * 16 of 256ths
                lsr.w   #2,d4
                lsr.w   #1,d4                   ; half of them over the middle
                move.w  #496-112,d1
                add.w   d4,d1
                lsl.w   #7,d1
                or.w    #ROWS,d1
                move.w  d1,(a1)
                addq.w  #1,d3                   ; and COLUMNS / 2 widths at its left
                add.w   d3,d3
                move.w  d7,d0
                mulu    #96,d0
                add.w   #64,d0                  ; middles at 256, 160 and 64
                sub.w   d3,d0
                lsl.w   #7,d0
                move.w  d0,(a1)

                addq.w  #COLUMNS,d6
                add.w   #170,d5                 ; a third of the journey ahead
                dbra    d7,.badge
                rte

fault:          bra.s   fault                   ; the watchdog resets the machine

palette:        dc.w    $8000, $0FEA, $0EC8, $0CA6, $0A84, $0862, $0641, $7FFF
                dc.w    $0114, $024B, $036E, $8000, $8000, $8000, $8000, $8000

                .crom
                .fill   128                     ; tile 0 stays empty
badge_tiles:    .tiles  "badge.bmp"
