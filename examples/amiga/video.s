* Video: a 16-colour bitmap of palette swatches and text in four bitplanes.
* The Amiga has no text mode or tiles: Denise shows bitplanes, each one bit of every pixel,
* fetched from chip RAM by DMA. A copper list sets up the display window, the plane
* pointers and the 16 colour registers at the top of every frame.
*
*	necro -t amiga -o video.exe examples/amiga/video.s
*
* The program takes over the hardware (no interrupts, its own copper list) and never
* returns, like most Amiga games and demos.
*
* How a planar display works: with 4 bitplanes, the colour of the pixel at (x, y) is
* a 4-bit number whose bit n comes from bitplane n+1: byte y*40 + x/8, bit 7 - x%8 of each
* plane. So a pixel of colour 13 (%1101) has its bit set in planes 1, 3 and 4. Drawing
* means setting or clearing bits in each plane; the 16 colour registers COLOR00-COLOR15
* say which RGB colour (4 bits each, $0RGB) each number shows.

PLANES		equ	4
ROW		equ	40			bytes per line: 320 pixels
HEIGHT		equ	256			PAL: 256 lines
PLANE_SIZE	equ	ROW*HEIGHT

	section	main,code_c			chip RAM: the copper reads this hunk

start	lea	CUSTOM,a6			a6 = $DFF000 for the whole program
	move.w	#$7fff,INTENA(a6)		bit 15 clear: disable every interrupt
	move.w	#$7fff,INTREQ(a6)		and clear any pending request
	move.w	#$7fff,DMACON(a6)		stop all DMA while we set up

* The copper list must hold the planes' addresses, which are only known once the
* program has been loaded: the CPU writes them in, 16 bits at a time.
	lea	planeptrs,a0
	move.l	#planes,d0
	moveq	#PLANES-1,d1
.ptr	swap	d0
	move.w	d0,2(a0)			BPLnPTH: the high word
	swap	d0
	move.w	d0,6(a0)			BPLnPTL: the low word
	addq.l	#8,a0
	add.l	#PLANE_SIZE,d0			the planes follow each other
	dbra	d1,.ptr

* 16 swatches in a 4x4 grid, one per colour: swatch c is filled in plane n when bit n-1
* of c is set. Each is 7 bytes (56 pixels) wide and 40 lines high.
	moveq	#0,d7				d7 = colour
.swatch	move.w	d7,d0
	and.w	#3,d0
	mulu	#9,d0
	addq.w	#3,d0				d0 = x in bytes: 3 + column * 9
	move.w	d7,d1
	lsr.w	#2,d1
	mulu	#48,d1
	add.w	#40,d1				d1 = y: 40 + row * 48
	mulu	#ROW,d1
	add.w	d0,d1				d1 = offset of the top left byte
	lea	planes,a0
	moveq	#0,d6				d6 = plane - 1
.plane	btst	d6,d7
	beq.s	.skip
	lea	0(a0,d1.w),a1
	moveq	#40-1,d2			lines
.line	moveq	#7-1,d3				bytes
	move.l	a1,a2
.pixels	st	(a2)+				8 pixels of this plane set
	dbra	d3,.pixels
	lea	ROW(a1),a1
	dbra	d2,.line
.skip	lea	PLANE_SIZE(a0),a0
	addq.w	#1,d6
	cmp.w	#PLANES,d6
	bne.s	.plane

* its number in the middle, drawn by flipping the bits of all four planes: the text
* shows in colour 15 - c, which the palette makes contrast with c
	move.w	d7,d0
	add.w	d0,d0
	lea	numbers,a0
	lea	0(a0,d0.w),a0
	lea	label,a1
	move.b	(a0)+,(a1)
	move.b	(a0),1(a1)
	move.l	a1,a0
	move.w	d1,d0
	add.w	#16*ROW+2,d0
	bsr	print4
	addq.w	#1,d7
	cmp.w	#16,d7
	bne	.swatch

* swatch 0 is the background colour: outline it in colour 8 (plane 4 alone)
	lea	planes+3*PLANE_SIZE+40*ROW+3,a0
	moveq	#7-1,d0
.edge	st	(a0)+				top
	st	39*ROW-1(a0)			bottom
	dbra	d0,.edge
	lea	planes+3*PLANE_SIZE+40*ROW+3,a0
	moveq	#40-1,d0
.sides	or.b	#$80,(a0)			left
	or.b	#$01,6(a0)			right
	lea	ROW(a0),a0
	dbra	d0,.sides

	lea	title,a0			colour 15: set in every plane
	move.w	#12*ROW+3,d0
	bsr	print4
	lea	footer,a0
	move.w	#236*ROW+4,d0
	bsr	print4

* Start the copper at our list, then turn on the DMA it and the bitplanes need.
	move.l	#copper,COP1LC(a6)
	move.w	d0,COPJMP1(a6)			any write restarts the copper at COP1LC
	move.w	#$8380,DMACON(a6)		SET | DMAEN | BPLEN | COPEN
forever	bra.s	forever				the hardware does the rest, every frame

* Prints the zero-terminated text at a0 into all four planes, from byte offset d0.
print4	moveq	#PLANES-1,d4
	lea	planes,a1
	add.w	d0,a1
.plane	move.l	a0,-(sp)
	bsr.s	print
	move.l	(sp)+,a0
	lea	PLANE_SIZE(a1),a1
	dbra	d4,.plane
	rts

* Prints the text at a0 into one plane from address a1, one byte (8 pixels) a character.
* The font bits are EORed in: on an empty plane that sets them, on a filled one it clears
* them. a1 is kept.
print	movem.l	d0-d2/a1-a3,-(sp)
.char	moveq	#0,d0
	move.b	(a0)+,d0
	beq.s	.done
	sub.w	#32,d0				the font starts at the space
	lsl.w	#3,d0
	lea	font,a2
	lea	0(a2,d0.w),a2
	move.l	a1,a3
	moveq	#8-1,d1
.row	move.b	(a2)+,d2
	eor.b	d2,(a3)
	lea	ROW(a3),a3
	dbra	d1,.row
	addq.l	#1,a1
	bra.s	.char
.done	movem.l	(sp)+,d0-d2/a1-a3
	rts

* The copper list: pairs of words, a register offset and the value to write there. The
* copper runs it from the top at every vertical blank.
copper	dc.w	DIWSTRT,$2c81			display window: line $2c, horizontal $81
	dc.w	DIWSTOP,$2cc1			to line $12c, $1c1: 320x256
	dc.w	DDFSTRT,$0038			fetch the planes' 20 words a line
	dc.w	DDFSTOP,$00d0			from colour clock $38 to $d0
	dc.w	BPLCON0,$4200			4 planes (bits 14-12), COLOR on (bit 9)
	dc.w	BPLCON1,0			no horizontal scroll
	dc.w	BPLCON2,0
	dc.w	BPL1MOD,0			nothing to skip at the end of each line:
	dc.w	BPL2MOD,0			the plane is exactly 40 bytes wide
* The palette: 0-7 dark, 8-15 bright, and colour 15 - c contrasting with colour c
	dc.w	COLOR00,$112,COLOR01,$822,COLOR02,$852,COLOR03,$282
	dc.w	COLOR04,$258,COLOR05,$628,COLOR06,$288,COLOR07,$555
	dc.w	COLOR08,$aaa,COLOR09,$8ee,COLOR10,$e8f,COLOR11,$8bf
	dc.w	COLOR12,$8f8,COLOR13,$fd6,COLOR14,$f88,COLOR15,$fff
* The plane pointers: the fetch moves them along, so they are set again every frame.
planeptrs
	dc.w	BPL1PTH,0,BPL1PTL,0
	dc.w	BPL2PTH,0,BPL2PTL,0
	dc.w	BPL3PTH,0,BPL3PTL,0
	dc.w	BPL4PTH,0,BPL4PTL,0
	dc.w	$ffff,$fffe			wait for a line that never comes: the end

title	dc.b	'AMIGA 500: 4 BITPLANES, 16 COLOURS',0
footer	dc.b	'PIXEL COLOUR = ONE BIT PER PLANE',0
numbers	dc.b	' 0 1 2 3 4 5 6 7 8 9101112131415'
label	dc.b	'  ',0
	even

* 8x8 font: the characters from ' ' to 'Z' (ASCII 32-90), 8 bytes each, top row first,
* bit 7 is the leftmost pixel
font	dc.b	$00,$00,$00,$00,$00,$00,$00,$00		space
	dc.b	$30,$78,$78,$30,$30,$00,$30,$00
	dc.b	$6c,$6c,$6c,$00,$00,$00,$00,$00
	dc.b	$6c,$6c,$fe,$6c,$fe,$6c,$6c,$00
	dc.b	$30,$7c,$c0,$78,$0c,$f8,$30,$00
	dc.b	$00,$c6,$cc,$18,$30,$66,$c6,$00
	dc.b	$38,$6c,$38,$76,$dc,$cc,$76,$00
	dc.b	$30,$30,$60,$00,$00,$00,$00,$00
	dc.b	$18,$30,$60,$60,$60,$30,$18,$00
	dc.b	$60,$30,$18,$18,$18,$30,$60,$00
	dc.b	$00,$66,$3c,$ff,$3c,$66,$00,$00
	dc.b	$00,$30,$30,$fc,$30,$30,$00,$00
	dc.b	$00,$00,$00,$00,$00,$30,$30,$60
	dc.b	$00,$00,$00,$fc,$00,$00,$00,$00
	dc.b	$00,$00,$00,$00,$00,$30,$30,$00
	dc.b	$06,$0c,$18,$30,$60,$c0,$80,$00
	dc.b	$7c,$c6,$ce,$de,$f6,$e6,$7c,$00		0
	dc.b	$30,$70,$30,$30,$30,$30,$fc,$00		1
	dc.b	$78,$cc,$0c,$38,$60,$cc,$fc,$00		2
	dc.b	$78,$cc,$0c,$38,$0c,$cc,$78,$00		3
	dc.b	$1c,$3c,$6c,$cc,$fe,$0c,$1e,$00		4
	dc.b	$fc,$c0,$f8,$0c,$0c,$cc,$78,$00		5
	dc.b	$38,$60,$c0,$f8,$cc,$cc,$78,$00		6
	dc.b	$fc,$cc,$0c,$18,$30,$30,$30,$00		7
	dc.b	$78,$cc,$cc,$78,$cc,$cc,$78,$00		8
	dc.b	$78,$cc,$cc,$7c,$0c,$18,$70,$00		9
	dc.b	$00,$30,$30,$00,$00,$30,$30,$00
	dc.b	$00,$30,$30,$00,$00,$30,$30,$60
	dc.b	$18,$30,$60,$c0,$60,$30,$18,$00
	dc.b	$00,$00,$fc,$00,$00,$fc,$00,$00
	dc.b	$60,$30,$18,$0c,$18,$30,$60,$00
	dc.b	$78,$cc,$0c,$18,$30,$00,$30,$00
	dc.b	$7c,$c6,$de,$de,$de,$c0,$78,$00
	dc.b	$30,$78,$cc,$cc,$fc,$cc,$cc,$00		A
	dc.b	$fc,$66,$66,$7c,$66,$66,$fc,$00		B
	dc.b	$3c,$66,$c0,$c0,$c0,$66,$3c,$00		C
	dc.b	$f8,$6c,$66,$66,$66,$6c,$f8,$00		D
	dc.b	$fe,$62,$68,$78,$68,$62,$fe,$00		E
	dc.b	$fe,$62,$68,$78,$68,$60,$f0,$00		F
	dc.b	$3c,$66,$c0,$c0,$ce,$66,$3e,$00		G
	dc.b	$cc,$cc,$cc,$fc,$cc,$cc,$cc,$00		H
	dc.b	$78,$30,$30,$30,$30,$30,$78,$00		I
	dc.b	$1e,$0c,$0c,$0c,$cc,$cc,$78,$00		J
	dc.b	$e6,$66,$6c,$78,$6c,$66,$e6,$00		K
	dc.b	$f0,$60,$60,$60,$62,$66,$fe,$00		L
	dc.b	$c6,$ee,$fe,$fe,$d6,$c6,$c6,$00		M
	dc.b	$c6,$e6,$f6,$de,$ce,$c6,$c6,$00		N
	dc.b	$38,$6c,$c6,$c6,$c6,$6c,$38,$00		O
	dc.b	$fc,$66,$66,$7c,$60,$60,$f0,$00		P
	dc.b	$78,$cc,$cc,$cc,$dc,$78,$1c,$00		Q
	dc.b	$fc,$66,$66,$7c,$6c,$66,$e6,$00		R
	dc.b	$78,$cc,$e0,$70,$1c,$cc,$78,$00		S
	dc.b	$fc,$b4,$30,$30,$30,$30,$78,$00		T
	dc.b	$cc,$cc,$cc,$cc,$cc,$cc,$fc,$00		U
	dc.b	$cc,$cc,$cc,$cc,$cc,$78,$30,$00		V
	dc.b	$c6,$c6,$c6,$d6,$fe,$ee,$c6,$00		W
	dc.b	$c6,$c6,$6c,$38,$38,$6c,$c6,$00		X
	dc.b	$cc,$cc,$cc,$78,$30,$30,$78,$00		Y
	dc.b	$fe,$c6,$8c,$18,$32,$66,$fe,$00		Z

	section	screen,bss_c			chip RAM, cleared by the loader
planes	ds.b	PLANE_SIZE*PLANES
