* Copper demo for the Amiga 500, in Motorola (Devpac) format.
*
*	necro -t amiga -o copper.exe examples/amiga/copper.s
*
* Every frame the CPU writes a new copper list, one or more instructions per scanline:
*
* - COLOR00 changes on every line: a dark blue gradient with six raster bars on top,
*   moving along a sine wave.
* - A one-bitplane NECROASSEMBLER logo bounces up and down. On each of its lines the
*   copper sets COLOR01 (a rainbow that scrolls through the letters), BPLCON1 (the
*   horizontal fine scroll: a sine wave that wobbles the letters) and BPL1MOD (a modulo
*   of -40 shows the same row of pixels again, stretching the 8x8 font to 4 lines a row).
* - Below the waterline the colours of the lines above it come back upside down, darker,
*   bluer and rippling.
*
* The program takes over the hardware and never returns. Two copper lists are used in
* turn: one is shown while the other is written.

TOP		equ	$2c		first display line
LINES		equ	256		display lines, $2c..$12b
BARS		equ	6
BAR_H		equ	15		lines per raster bar
CHARS		equ	14		letters in NECROASSEMBLER
SCALE		equ	4		lines per row of the 8x8 font
LOGO_H		equ	8*SCALE
LOGO_X		equ	(40-CHARS*2)/2	byte offset of the logo in a plane row
HEADER_N	equ	10		register settings at the start of the list
WATER		equ	200		the waterline

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)	no interrupts
	move.w	#$7fff,DMACON(a6)	no DMA while we set up
	bsr	draw_logo

	moveq	#0,d7			d7 = frame counter
	lea	copper_a,a5		a5 = list being written
	lea	copper_b,a4		a4 = list being shown
	bsr	build
	move.l	a5,COP1LC(a6)
	move.w	d0,COPJMP1(a6)		start the copper there
	move.w	#$8380,DMACON(a6)	DMA on: copper and bitplanes
	exg	a4,a5

frame	move.l	VPOSR(a6),d0		wait for line 303, below the display
	and.l	#$1ff00,d0
	cmp.l	#303<<8,d0
	bne.s	frame
	addq.w	#1,d7
	bsr	build
	move.l	a5,COP1LC(a6)		used from the next frame on
	exg	a4,a5
	bra.s	frame

* Draws the logo into the bitplane, every pixel of the font doubled horizontally.
draw_logo
	lea	text,a0
	lea	plane+LOGO_X,a1
	moveq	#CHARS-1,d5
.char	moveq	#0,d0
	move.b	(a0)+,d0
	lsl.w	#3,d0
	lea	font,a2
	add.w	d0,a2
	move.l	a1,a3
	moveq	#7,d6
.row	move.b	(a2)+,d0
	moveq	#0,d1
	moveq	#7,d3
.bit	add.b	d0,d0			next pixel into carry
	scs	d4
	and.w	#3,d4
	add.w	d1,d1
	add.w	d1,d1
	or.w	d4,d1			two pixels out
	dbra	d3,.bit
	move.w	d1,(a3)
	lea	40(a3),a3
	dbra	d6,.row
	addq.l	#2,a1
	dbra	d5,.char
	rts

* Writes the copper list for frame d7 at a5.
build	lea	lines,a0		background gradient
	moveq	#0,d0
.bg	move.w	d0,d1
	lsr.w	#5,d1			blue 0..7
	move.w	d0,d2
	lsr.w	#6,d2
	lsl.w	#4,d2			green 0..3
	or.w	d2,d1
	move.w	d1,(a0)+
	addq.w	#1,d0
	cmp.w	#LINES,d0
	bne.s	.bg

	lea	sine,a1			raster bars
	lea	bars,a2
	move.w	d7,d5
	add.w	d5,d5
	moveq	#BARS-1,d6
.bar	move.w	d5,d0
	and.w	#255,d0
	move.b	0(a1,d0.w),d0
	ext.w	d0
	muls	#5,d0
	asr.w	#3,d0			-79..79
	add.w	#92,d0
	add.w	d0,d0
	lea	lines,a0
	add.w	d0,a0
	moveq	#BAR_H-1,d1
.barln	move.w	(a2)+,(a0)+
	dbra	d1,.barln
	add.w	#12,d5			the next bar trails behind
	dbra	d6,.bar

	lea	lines+WATER*2,a0	the reflection
	move.l	a0,a2
	move.w	d7,d5
	lsl.w	#2,d5
	moveq	#LINES-WATER-1,d6
.water	move.w	d5,d0
	and.w	#255,d0
	move.b	0(a1,d0.w),d0
	ext.w	d0
	asr.w	#5,d0			ripple: -4..3 lines
	add.w	d0,d0
	move.w	-2(a2,d0.w),d1
	lsr.w	#1,d1
	and.w	#$777,d1		half as bright
	or.w	#$003,d1		and bluer
	move.w	d1,(a0)+
	subq.l	#2,a2
	add.w	#13,d5
	dbra	d6,.water

	move.w	d7,d0			the logo bounces
	add.w	d0,d0
	and.w	#255,d0
	move.b	0(a1,d0.w),d0
	ext.w	d0
	asr.w	#2,d0
	add.w	#100,d0
	move.w	d0,d4			d4 = first logo line
	move.w	d0,d3
	add.w	#LOGO_H,d3		d3 = first line after it

	move.l	a5,a0
	lea	header,a2
	moveq	#HEADER_N-1,d1
.head	move.l	(a2)+,(a0)+
	dbra	d1,.head
	move.l	#plane,d0
	swap	d0
	move.w	#BPL1PTH,(a0)+
	move.w	d0,(a0)+
	swap	d0
	move.w	#BPL1PTH+2,(a0)+
	move.w	d0,(a0)+

	lea	lines,a2
	lea	rainbow,a3
	moveq	#0,d0			d0 = line
.line	move.w	d0,d1
	add.w	#TOP,d1
	cmp.w	#$100,d1
	bne.s	.wait
	move.l	#$ffdffffe,(a0)+	past line 255: wait for its end first
.wait	lsl.w	#8,d1
	or.w	#$07,d1
	move.w	d1,(a0)+		wait for the line
	move.w	#$fffe,(a0)+
	move.w	#COLOR00,(a0)+
	move.w	(a2)+,(a0)+
	cmp.w	d4,d0
	blt	.next
	beq.s	.first
	cmp.w	d3,d0
	blt.s	.logo
	bne	.next
	move.l	#BPLCON0*$10000+$0200,(a0)+	no bitplanes below the logo
	bra	.next
.first	move.l	#BPLCON0*$10000+$1200,(a0)+	one bitplane
	moveq	#SCALE,d2		d2 = lines left in this font row

.logo	move.w	d0,d1
	sub.w	d4,d1			line in the logo
	move.w	d1,d5			wobble
	add.w	d5,d5
	add.w	d7,d5
	add.w	d7,d5
	add.w	d7,d5
	and.w	#255,d5
	move.b	0(a1,d5.w),d5
	ext.w	d5
	add.w	#128,d5
	lsr.w	#5,d5			0..7 pixels
	move.w	d5,d6
	lsl.w	#4,d6
	or.w	d6,d5
	move.w	#BPLCON1,(a0)+
	move.w	d5,(a0)+
	add.w	d7,d1			colour
	and.w	#63,d1
	add.w	d1,d1
	move.w	#COLOR01,(a0)+
	move.w	0(a3,d1.w),(a0)+
	move.w	#BPL1MOD,(a0)+
	subq.w	#1,d2
	bne.s	.again
	moveq	#SCALE,d2
	clr.w	(a0)+			next font row
	bra.s	.next
.again	move.w	#-40,(a0)+		the same row again

.next	addq.w	#1,d0
	cmp.w	#LINES,d0
	bne	.line

	move.l	#$2c07fffe,(a0)+	line $12c: black border below
	move.l	#COLOR00*$10000,(a0)+
	move.l	#$fffffffe,(a0)+	end of the list
	rts

header	dc.w	DIWSTRT,$2c81,DIWSTOP,$2cc1,DDFSTRT,$0038,DDFSTOP,$00d0
	dc.w	BPLCON0,$0200,BPLCON1,0,BPLCON2,0,BPL1MOD,0
	dc.w	COLOR00,0,COLOR01,0

* 8x8 font, only the letters we need: N E C R O A S M B L
font	dc.b	$c6,$e6,$f6,$de,$ce,$c6,$c6,0
	dc.b	$fe,$c0,$c0,$fc,$c0,$c0,$fe,0
	dc.b	$7c,$c6,$c0,$c0,$c0,$c6,$7c,0
	dc.b	$fc,$c6,$c6,$fc,$d8,$cc,$c6,0
	dc.b	$7c,$c6,$c6,$c6,$c6,$c6,$7c,0
	dc.b	$38,$6c,$c6,$c6,$fe,$c6,$c6,0
	dc.b	$7c,$c6,$c0,$7c,$06,$c6,$7c,0
	dc.b	$c6,$ee,$fe,$d6,$c6,$c6,$c6,0
	dc.b	$fc,$c6,$c6,$fc,$c6,$c6,$fc,0
	dc.b	$c0,$c0,$c0,$c0,$c0,$c0,$fe,0

text	dc.b	0,1,2,3,4,5,6,6,1,7,8,9,1,3	N E C R O A S S E M B L E R
	even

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

* raster bars: dark at the edges, a white highlight in the middle
bars	dc.w	$000,$310,$711,$911,$c21,$f33,$f77,$fba,$f77,$f33,$c21,$911,$711,$310,$000
	dc.w	$000,$320,$750,$970,$c80,$fb1,$ff5,$ff9,$ff5,$fb1,$c80,$970,$750,$320,$000
	dc.w	$000,$131,$171,$292,$2c2,$4f4,$8f8,$cfc,$8f8,$4f4,$2c2,$292,$171,$131,$000
	dc.w	$000,$033,$067,$089,$0bc,$1df,$5ff,$9ff,$5ff,$1df,$0bc,$089,$067,$033,$000
	dc.w	$000,$113,$237,$349,$45c,$57f,$abf,$dff,$abf,$57f,$45c,$349,$237,$113,$000
	dc.w	$000,$313,$717,$929,$c2c,$f4f,$f8f,$fcf,$f8f,$f4f,$c2c,$929,$717,$313,$000

rainbow	dc.w	$f77,$f87,$f87,$f97,$fa7,$fb7,$fb7,$fc7,$fd7,$fe7,$fe7,$ff7,$ef7,$df7,$cf7,$cf7
	dc.w	$bf7,$af7,$9f7,$9f7,$8f7,$7f7,$7f7,$7f8,$7f9,$7fa,$7fa,$7fb,$7fc,$7fd,$7fd,$7fe
	dc.w	$7ff,$7ef,$7df,$7df,$7cf,$7bf,$7af,$7af,$79f,$78f,$77f,$77f,$87f,$97f,$97f,$a7f
	dc.w	$b7f,$c7f,$c7f,$d7f,$e7f,$f7f,$f7e,$f7e,$f7d,$f7c,$f7b,$f7b,$f7a,$f79,$f78,$f78

* work areas (chip RAM: the whole program is loaded there)
lines	ds.w	LINES			COLOR00 for every line
plane	ds.b	40*8			the logo bitplane
copper_a	ds.l	1024
copper_b	ds.l	1024
	end
