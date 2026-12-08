* The blitter's area fill, checked by the 68000 in chip RAM: two outlines two words wide, copied
* from A to D with the fill on, in descending mode as the HRM requires (the pointers start at the
* last word, and the fill runs from the right of each row to its left).
*
* 1. A hexagon, one edge pixel on each side of each row, filled inclusively: each row is set
*    from its left edge to its right edge, both kept.
* 2. Rows of one and two spans, one crossing the middle of the row from one word into the other,
*    filled exclusively: of each pair of edges the right one stays and the left one is cleared.
*
* RESULT holds $600D when every check passes, otherwise the number of the first failing check.

RESULT	equ	$10000
IFE	equ	1<<3				BLTCON1: inclusive fill
EFE	equ	1<<4				exclusive fill
DESC	equ	1<<1				descending

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	lea	RESULT,a5
	move.w	#$ffff,(a5)			not finished
	move.w	#$8240,DMACON(a6)		SET | DMAEN | BLTEN

* 1: the hexagon, inclusive.
	lea	out1+6*4-2,a0			the last word
	lea	dst+6*4-2,a1
	move.w	#DESC|IFE,d0
	move.w	#6<<6|2,d1
	bsr	fill
	moveq	#1,d6
	lea	inc1,a0
	moveq	#6*2,d0
	bsr	check
	bne.s	report
	moveq	#2,d6				2: BZERO clear, D was not all zeros
	btst	#13-8,DMACONR(a6)
	bne.s	report

* 3: the spans, exclusive.
	lea	out2+4*4-2,a0
	lea	dst+4*4-2,a1
	move.w	#DESC|EFE,d0
	move.w	#4<<6|2,d1
	bsr	fill
	moveq	#3,d6
	lea	exc2,a0
	moveq	#4*2,d0
	bsr	check
	bne.s	report

	move.w	#$600d,d6
report	move.w	d6,(a5)
.halt	bra.s	.halt

* Copies a0 to a1 (both at the last word) with the fill: BLTCON1 in d0, BLTSIZE in d1.
fill	bsr.s	bwait
	move.w	#$09f0,BLTCON0(a6)		A and D, D = A
	move.w	d0,BLTCON1(a6)
	move.l	#$ffffffff,BLTAFWM(a6)
	move.l	#0,BLTAMOD(a6)			BLTAMOD and BLTDMOD
	move.l	a0,BLTAPTH(a6)
	move.l	a1,BLTDPTH(a6)
	move.w	d1,BLTSIZE(a6)

* Waits for the blitter: the first test of BBUSY can come too early.
bwait	btst	#14-8,DMACONR(a6)
.busy	btst	#14-8,DMACONR(a6)
	bne.s	.busy
	rts

* Compares the d0 words at dst with those at a0: Z set when they are equal.
check	lea	dst,a1
	subq.w	#1,d0
.loop	cmpm.w	(a0)+,(a1)+
	dbne	d0,.loop
	rts

* Edge pixels at columns 14-17, 12-19, 10-21, 10-21, 12-19, 14-17.
out1	dc.w	$0002,$4000,$0008,$1000,$0020,$0400,$0020,$0400,$0008,$1000,$0002,$4000
inc1	dc.w	$0003,$c000,$000f,$f000,$003f,$fc00,$003f,$fc00,$000f,$f000,$0003,$c000

* Edges at 8 and 24; 2, 6, 20 and 28; 0 and 31; 15 and 16.
out2	dc.w	$0080,$0080,$2200,$0808,$8000,$0001,$0001,$8000
exc2	dc.w	$007f,$ff80,$1e00,$07f8,$7fff,$ffff,$0000,$8000

	section	buffers,bss_c
dst	ds.w	6*2
