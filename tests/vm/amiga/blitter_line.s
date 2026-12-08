* The blitter's line mode: a star of 16 lines from (CX, CY), two in each octant, drawn with the
* HRM's register setup and LF $4A (XOR) into a cleared plane. A 68000 Bresenham loop, running
* the HRM's decision term the same way, XORs the same lines into another buffer; the two must
* have the same checksum, and the same words.
*
* RESULT holds $600D when every check passes, otherwise the number of the first failing check;
* then the two checksums, and VPOSR and VHPOSR read before the first line and after the last
* one ends (the star's time, for timing checks).

RESULT	equ	$10000
ROWB	equ	40				the plane: 320 x 80 pixels
ROWS	equ	80
CX	equ	48
CY	equ	40

	rsreset
res_status	rs.w	1
res_blit	rs.l	1			the checksum of the blitter's plane
res_soft	rs.l	1			and of the 68000's
res_vpos0	rs.w	1
res_vhpos0	rs.w	1
res_vpos1	rs.w	1
res_vhpos1	rs.w	1

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	lea	RESULT,a5
	move.w	#$ffff,res_status(a5)		not finished
	move.w	#$8240,DMACON(a6)		SET | DMAEN | BLTEN

	lea	plane,a0
	bsr	clear
	lea	soft,a0
	bsr	clear

* The star with the blitter.
	move.w	VPOSR(a6),res_vpos0(a5)
	move.w	VHPOSR(a6),res_vhpos0(a5)
	lea	ends,a2
	moveq	#16-1,d7
.blit	moveq	#CX,d0
	moveq	#CY,d1
	move.w	(a2)+,d2
	move.w	(a2)+,d3
	bsr	bline
	dbra	d7,.blit
	bsr	bwait
	move.w	VPOSR(a6),res_vpos1(a5)
	move.w	VHPOSR(a6),res_vhpos1(a5)

* The star with the 68000.
	lea	ends,a2
	moveq	#16-1,d7
.soft	moveq	#CX,d0
	moveq	#CY,d1
	move.w	(a2)+,d2
	move.w	(a2)+,d3
	bsr	sline
	dbra	d7,.soft

	lea	plane,a0
	bsr	sum
	move.l	d0,res_blit(a5)
	moveq	#1,d6				1: the blitter drew something
	tst.l	d0
	beq.s	report
	moveq	#2,d6				2: BZERO clear after the last line
	btst	#13-8,DMACONR(a6)
	bne.s	report
	lea	soft,a0
	bsr	sum
	move.l	d0,res_soft(a5)
	moveq	#3,d6				3: the checksums are equal
	cmp.l	res_blit(a5),d0
	bne.s	report
	moveq	#4,d6				4: so is every word
	lea	plane,a0
	lea	soft,a1
	move.w	#ROWB*ROWS/2-1,d0
.cmp	cmpm.w	(a0)+,(a1)+
	dbne	d0,.cmp
	bne.s	report

	move.w	#$600d,d6
report	move.w	d6,res_status(a5)
.halt	bra.s	.halt

* Draws a line with the blitter from (d0, d1) to (d2, d3), XOR into the plane: the HRM's setup.
bline	movem.l	d0-d7/a0-a1,-(sp)
	moveq	#0,d4				the octant: bit 0 left, bit 1 up, bit 2 y-major
	sub.w	d0,d2				d2 = dx
	bpl.s	.right
	neg.w	d2
	moveq	#1,d4
.right	sub.w	d1,d3				d3 = dy
	bpl.s	.down
	neg.w	d3
	addq.w	#2,d4
.down	cmp.w	d3,d2
	bhs.s	.xmaj
	exg	d2,d3				y-major: d2 the major delta, d3 the minor
	addq.w	#4,d4
.xmaj	moveq	#0,d5
	lea	octants(pc),a1
	move.b	(a1,d4.w),d5			BLTCON1: the octant and LINE
	add.w	d3,d3
	add.w	d3,d3				d3 = 4dy: BLTBMOD
	move.w	d3,d6
	sub.w	d2,d6
	sub.w	d2,d6				d6 = 4dy - 2dx: BLTAPTL
	bpl.s	.pos
	or.w	#$0040,d5			SIGN
.pos	move.w	d6,d7
	sub.w	d2,d7
	sub.w	d2,d7				d7 = 4dy - 4dx: BLTAMOD
	lea	plane,a0			the word of the first pixel
	mulu	#ROWB,d1
	adda.l	d1,a0
	move.w	d0,d1
	lsr.w	#4,d1
	add.w	d1,d1
	adda.w	d1,a0
	and.w	#15,d0
	ror.w	#4,d0
	or.w	#$0b4a,d0			BLTCON0: ASH, A, C and D, D = A ^ C (B $FFFF)
	addq.w	#1,d2
	lsl.w	#6,d2
	addq.w	#2,d2				BLTSIZE: dx + 1 rows, 2 words
	bsr.s	bwait
	move.w	d0,BLTCON0(a6)
	move.w	d5,BLTCON1(a6)
	move.w	d6,BLTAPTL(a6)
	move.w	d7,BLTAMOD(a6)
	move.w	d3,BLTBMOD(a6)
	move.w	#ROWB,BLTCMOD(a6)
	move.w	#ROWB,BLTDMOD(a6)
	move.l	a0,BLTCPTH(a6)
	move.l	a0,BLTDPTH(a6)
	move.w	#$8000,BLTADAT(a6)
	move.w	#$ffff,BLTBDAT(a6)		solid
	move.l	#$ffffffff,BLTAFWM(a6)
	move.w	d2,BLTSIZE(a6)
	movem.l	(sp)+,d0-d7/a0-a1
	rts

* BLTCON1 for each octant index: x-major SUD, SUL when going up, AUL when going left; y-major
* SUL when going left, AUL when going up. LINE in bit 0.
octants	dc.b	$11,$15,$19,$1d,$01,$09,$05,$0d

* Waits for the blitter: the first test of BBUSY can come too early.
bwait	btst	#14-8,DMACONR(a6)
.busy	btst	#14-8,DMACONR(a6)
	bne.s	.busy
	rts

* Draws a line with the 68000 from (d0, d1) to (d2, d3), XOR into soft: Bresenham with the
* HRM's decision term, 4dy - 2dx, stepping the minor axis when it is not negative.
sline	movem.l	d0-d7/a0-a1,-(sp)
	moveq	#1,d4				d4: x's step
	sub.w	d0,d2
	bpl.s	.right
	neg.w	d2
	moveq	#-1,d4
.right	moveq	#ROWB,d5			d5: the row's step in bytes
	sub.w	d1,d3
	bpl.s	.down
	neg.w	d3
	moveq	#-ROWB,d5
.down	lea	soft,a0				a0: the row
	mulu	#ROWB,d1
	adda.l	d1,a0
	cmp.w	d3,d2
	blo.s	.ymaj
	move.w	d3,d6				x-major: d2 = dx, d3 = dy
	add.w	d6,d6
	add.w	d6,d6				d6 = 4dy
	move.w	d6,d7
	sub.w	d2,d7
	sub.w	d2,d7				d7 = 4dy - 2dx
	move.w	d2,d1				dx + 1 pixels
	move.w	d2,d3
	add.w	d3,d3
	add.w	d3,d3				d3 = 4dx
.xl	bsr.s	plot
	tst.w	d7
	bmi.s	.xn
	adda.w	d5,a0
	sub.w	d3,d7
.xn	add.w	d6,d7
	add.w	d4,d0
	dbra	d1,.xl
	bra.s	.done
.ymaj	move.w	d2,d6				y-major: d3 = dy, d2 = dx
	add.w	d6,d6
	add.w	d6,d6				d6 = 4dx
	move.w	d6,d7
	sub.w	d3,d7
	sub.w	d3,d7				d7 = 4dx - 2dy
	move.w	d3,d1				dy + 1 pixels
	move.w	d3,d2
	add.w	d2,d2
	add.w	d2,d2				d2 = 4dy
.yl	bsr.s	plot
	tst.w	d7
	bmi.s	.yn
	add.w	d4,d0
	sub.w	d2,d7
.yn	add.w	d6,d7
	adda.w	d5,a0
	dbra	d1,.yl
.done	movem.l	(sp)+,d0-d7/a0-a1
	rts

* XORs pixel d0 of the row at a0.
plot	movea.l	a0,a1
	move.w	d0,-(sp)
	lsr.w	#3,d0
	adda.w	d0,a1
	move.w	(sp),d0
	not.w	d0				bit 7 - (x & 7): BCHG takes it modulo 8
	bchg	d0,(a1)
	move.w	(sp)+,d0
	rts

* Clears the plane at a0.
clear	move.w	#ROWB*ROWS/4-1,d0
.loop	clr.l	(a0)+
	dbra	d0,.loop
	rts

* d0 = a checksum of the plane at a0.
sum	moveq	#0,d0
	move.w	#ROWB*ROWS/2-1,d1
.loop	rol.l	#3,d0
	moveq	#0,d2
	move.w	(a0)+,d2
	add.l	d2,d0
	dbra	d1,.loop
	rts

* The star's end points: two lines in each octant (counterclockwise from east), none on an axis
* or a diagonal, and no line the mirror of another, so that a step the wrong way shows.
ends	dc.w	CX+30,CY-11, CX+22,CY-9, CX+12,CY-29, CX+5,CY-20
	dc.w	CX-7,CY-27, CX-14,CY-24, CX-28,CY-13, CX-20,CY-3
	dc.w	CX-26,CY+8, CX-31,CY+17, CX-9,CY+22, CX-16,CY+30
	dc.w	CX+4,CY+25, CX+13,CY+19, CX+23,CY+6, CX+29,CY+14

	section	buffers,bss_c
plane	ds.b	ROWB*ROWS
soft	ds.b	ROWB*ROWS
