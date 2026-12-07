* Scroll: a 640x512 playfield scrolled smoothly in a circle, on both axes at once.
* Horizontal scrolling uses BPLCON1, which delays the planes by 0-15 pixels, plus the
* bitplane pointers moved by whole words; vertical scrolling moves the pointers by whole
* lines. The copper list reloads both every frame, and the CPU rewrites the values.
*
*	necro -t amiga -o scroll.exe examples/amiga/scroll.s
*
* The playfield is bigger than the screen: 2 bitplanes (4 colours) of 640x512 pixels,
* 80 bytes a line. The screen shows a 320x256 window of it starting at (x, y):
*
* - The plane pointers start at y * 80 + (x / 16) * 2: Denise fetches from there.
* - DDFSTRT is $30 instead of $38: the fetch starts one word (16 pixels) early, so 21
*   words are read for each line, and the extra one is hidden left of the window.
* - BPLCON1 = 15 - x % 16 (for both playfields: bits 7-4 and 3-0) delays the picture by
*   that many pixels, which brings pixel x itself to the left edge.
* - BPL1MOD/BPL2MOD = 80 - 42 = 38: the bytes skipped at the end of each fetched line to
*   reach the start of the next one in the wide playfield.

ROW		equ	80			bytes per line of the playfield
HEIGHT		equ	512
PLANE_SIZE	equ	ROW*HEIGHT
FETCH		equ	42			bytes fetched per line: 21 words
MAXX		equ	640-320-16		the extra word must stay inside the line
MAXY		equ	HEIGHT-256

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	bsr	draw

	moveq	#0,d7				d7 = frame counter
	bsr	position
	move.l	#copper,COP1LC(a6)
	move.w	d0,COPJMP1(a6)
	move.w	#$8380,DMACON(a6)		SET | DMAEN | BPLEN | COPEN

loop	bsr	wait_frame			the copper list is read at the top of
	addq.w	#1,d7				the frame: change it below the display
	bsr	position
	bra.s	loop

* Writes the plane pointers and the fine scroll for frame d7 into the copper list. The
* view goes round a circle: x = 152 + 148 cos t, y = 128 + 126 sin t.
position
	lea	sine,a0
	move.w	d7,d0
	add.w	#64,d0				cos t = sin (t + 90 degrees)
	and.w	#255,d0
	move.b	0(a0,d0.w),d0
	ext.w	d0
	muls	#148,d0
	asr.l	#7,d0
	add.w	#152,d0				d0 = x, 4..300
	move.w	d7,d1
	and.w	#255,d1
	move.b	0(a0,d1.w),d1
	ext.w	d1
	muls	#126,d1
	asr.l	#7,d1
	add.w	#128,d1				d1 = y, 2..254

	mulu	#ROW,d1				pointer: y * 80 + (x / 16) * 2
	move.w	d0,d2
	lsr.w	#4,d2
	add.w	d2,d2
	add.w	d2,d1
	move.l	#playfield,d2
	add.l	d1,d2
	lea	planeptrs,a0
	move.w	d2,6(a0)			plane 1
	swap	d2
	move.w	d2,2(a0)
	swap	d2
	add.l	#PLANE_SIZE,d2
	move.w	d2,14(a0)			plane 2
	swap	d2
	move.w	d2,10(a0)

	not.w	d0				15 - x % 16
	and.w	#15,d0
	move.w	d0,d1
	lsl.w	#4,d1
	or.w	d1,d0				the same delay for both playfields
	move.w	d0,fine+2
	rts

* Draws the playfield: a checkerboard of 32x32 tiles in colours 1 and 2, with a line of
* colour 0 on their top and left edges, then text in colour 3 on dark boxes.
draw	lea	playfield,a0			a0 = plane 1
	move.l	a0,a1
	add.l	#PLANE_SIZE,a1			a1 = plane 2 (too far for lea d16(a0))
	moveq	#0,d0				d0 = line
.line	moveq	#0,d1				d1 = tile column
	move.w	d0,d2
	lsr.w	#5,d2				d2 = tile row
.tile	move.l	#$7fffffff,d3			the left edge in colour 0
	moveq	#31,d4
	and.w	d0,d4
	bne.s	.edge
	moveq	#0,d3				the top line in colour 0
.edge	move.w	d1,d4
	add.w	d2,d4
	btst	#0,d4
	bne.s	.two
	move.l	d3,(a0)+			colour 1: plane 1
	clr.l	(a1)+
	bra.s	.next
.two	clr.l	(a0)+				colour 2: plane 2
	move.l	d3,(a1)+
.next	addq.w	#1,d1
	cmp.w	#ROW/4,d1
	bne.s	.tile
	addq.w	#1,d0
	cmp.w	#HEIGHT,d0
	bne.s	.line

	lea	texts,a0			the text: line, byte column, text
.item	move.w	(a0)+,d0
	bmi.s	.done
	mulu	#ROW,d0
	add.w	(a0)+,d0
	lea	playfield,a1
	add.l	d0,a1
	bsr.s	print
	bra.s	.item
.done	rts

* Prints the text at a0 in colour 3 at a1 (in plane 1) on a dark box; a0 is left after
* the text, aligned to a word.
print	move.l	a0,a2				the box: 2 lines above and below, 1 byte
.len	tst.b	(a2)+				left and right
	bne.s	.len
	move.l	a2,d1
	sub.l	a0,d1
	addq.w	#1,d1				d1 = length + 2 - 1
	lea	-2*ROW-1(a1),a2
	moveq	#12-1,d2
.boxln	move.l	a2,a3
	move.l	a2,a4
	add.l	#PLANE_SIZE,a4
	move.w	d1,d3
.box	clr.b	(a3)+
	clr.b	(a4)+
	dbra	d3,.box
	lea	ROW(a2),a2
	dbra	d2,.boxln

.char	moveq	#0,d0
	move.b	(a0)+,d0
	beq.s	.finish
	sub.w	#32,d0
	lsl.w	#3,d0
	lea	font,a2
	add.w	d0,a2
	move.l	a1,a3
	moveq	#8-1,d1
.row	move.b	(a2)+,d0
	move.b	d0,(a3)				colour 3: the bit in both planes
	add.l	#PLANE_SIZE,a3
	move.b	d0,(a3)
	sub.l	#PLANE_SIZE-ROW,a3
	dbra	d1,.row
	addq.l	#1,a1
	bra.s	.char
.finish	move.l	a0,d0				to a word boundary
	addq.l	#1,d0
	and.w	#$fffe,d0
	move.l	d0,a0
	rts

wait_frame
.leave	move.l	VPOSR(a6),d0			leave line 303, then wait for it
	and.l	#$1ff00,d0
	cmp.l	#303<<8,d0
	beq.s	.leave
.wait	move.l	VPOSR(a6),d0
	and.l	#$1ff00,d0
	cmp.l	#303<<8,d0
	bne.s	.wait
	rts

copper	dc.w	DIWSTRT,$2c81,DIWSTOP,$2cc1	the usual 320x256 window
	dc.w	DDFSTRT,$0030			one word earlier than $38
	dc.w	DDFSTOP,$00d0
	dc.w	BPLCON0,$2200			2 planes
	dc.w	BPLCON2,0
	dc.w	BPL1MOD,ROW-FETCH		38: skip the rest of each wide line
	dc.w	BPL2MOD,ROW-FETCH
	dc.w	COLOR00,$113,COLOR01,$247,COLOR02,$36a,COLOR03,$fe4
fine	dc.w	BPLCON1,0			the fine scroll, rewritten every frame
planeptrs
	dc.w	BPL1PTH,0,BPL1PTL,0		and the pointers
	dc.w	BPL2PTH,0,BPL2PTL,0
	dc.w	$ffff,$fffe

* line, byte column, text
texts	dc.w	12,30
	dc.b	'SMOOTH SCROLLING ON THE AMIGA',0
	even
	dc.w	76,6
	dc.b	'BPLCON1 DELAYS THE PLANES BY 0-15 PIXELS',0
	even
	dc.w	140,34
	dc.b	'THE PLANE POINTERS MOVE BY WHOLE WORDS',0
	even
	dc.w	204,10
	dc.b	'DDFSTRT $30 FETCHES ONE EXTRA WORD',0
	even
	dc.w	268,40
	dc.b	'MODULO: 80 - 42 = 38 BYTES',0
	even
	dc.w	332,4
	dc.b	'DOWN: 80 BYTES A LINE ON THE POINTERS',0
	even
	dc.w	396,36
	dc.b	'THE COPPER RELOADS THEM EVERY FRAME',0
	even
	dc.w	460,26
	dc.b	'640 X 512 PIXELS IN 2 BITPLANES',0
	even
	dc.w	-1

sine	dc.b	0,3,6,9,12,16,19,22,25,28,31,34,37,40,43,46
	dc.b	49,51,54,57,60,63,65,68,71,73,76,78,81,83,85,88
	dc.b	90,92,94,96,98,100,102,104,106,107,109,111,112,113,115,116
	dc.b	117,118,120,121,122,122,123,124,125,125,126,126,126,127,127,127
	dc.b	127,127,127,127,126,126,126,125,125,124,123,122,122,121,120,118
	dc.b	117,116,115,113,112,111,109,107,106,104,102,100,98,96,94,92
	dc.b	90,88,85,83,81,78,76,73,71,68,65,63,60,57,54,51
	dc.b	49,46,43,40,37,34,31,28,25,22,19,16,12,9,6,3
	dc.b	0,-3,-6,-9,-12,-16,-19,-22,-25,-28,-31,-34,-37,-40,-43,-46
	dc.b	-49,-51,-54,-57,-60,-63,-65,-68,-71,-73,-76,-78,-81,-83,-85,-88
	dc.b	-90,-92,-94,-96,-98,-100,-102,-104,-106,-107,-109,-111,-112,-113,-115,-116
	dc.b	-117,-118,-120,-121,-122,-122,-123,-124,-125,-125,-126,-126,-126,-127,-127,-127
	dc.b	-127,-127,-127,-127,-126,-126,-126,-125,-125,-124,-123,-122,-122,-121,-120,-118
	dc.b	-117,-116,-115,-113,-112,-111,-109,-107,-106,-104,-102,-100,-98,-96,-94,-92
	dc.b	-90,-88,-85,-83,-81,-78,-76,-73,-71,-68,-65,-63,-60,-57,-54,-51
	dc.b	-49,-46,-43,-40,-37,-34,-31,-28,-25,-22,-19,-16,-12,-9,-6,-3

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

	section	screen,bss_c
playfield	ds.b	PLANE_SIZE*2
