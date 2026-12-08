* The blitter in area mode, checked by the 68000 in chip RAM after each blit: a copy from A
* to D with modulos, a cookie cut (D = A ? B : C, LF = $CA), a copy shifted right by 4 with
* the extra word masked by BLTALWM, and a descending copy with both masks. Then two clears of
* a 64 x 32 word block while the 68000 polls DMACONR, counting the polls until BBUSY clears:
* once with BLTPRI clear and once with BLTPRI set ("blitter nasty"). A clear uses D only,
* one cycle in two idle, and the blitter's idle cycles are free for the 68000 either way.
* Last, a copy of the block onto itself (A and D, no idle cycle) with BLTPRI set: the 68000
* waits for the blit's end, where with BLTPRI clear it would get one even colour clock after
* three the blitter refused it.
*
* RESULT holds $600D when every check passes, otherwise the number of the first failing
* check; the three poll counts follow.

RESULT	equ	$10000
DSTW	equ	16				words in the destination: 4 x 4
BIGW	equ	64				the cleared block: 64 words x 32 rows
BIGH	equ	32

	rsreset
res_status	rs.w	1
res_polls	rs.w	1			polls until BBUSY cleared, BLTPRI clear
res_nasty	rs.w	1			the same with BLTPRI set
res_copy	rs.w	1			a copy, no idle cycle, BLTPRI set

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	lea	RESULT,a5
	move.w	#$ffff,res_status(a5)		not finished
	move.w	#$8240,DMACON(a6)		SET | DMAEN | BLTEN

* A copy: a 2 x 3 block from A into a destination 4 words wide.
	bsr	clear
	move.l	#$09f00000,BLTCON0(a6)		A and D, D = A
	move.l	#$ffffffff,BLTAFWM(a6)
	move.w	#0,BLTAMOD(a6)
	move.w	#4,BLTDMOD(a6)
	move.l	#src1,BLTAPTH(a6)
	move.l	#dst,BLTDPTH(a6)
	move.w	#3<<6|2,BLTSIZE(a6)
	bsr	bwait
	moveq	#1,d6				1: the copy
	lea	want1,a0
	bsr	check
	bne	report
	moveq	#2,d6				2: BZERO clear after words that were not
	btst	#13-8,DMACONR(a6)
	bne	report
	moveq	#3,d6				3: the blit's end requested BLIT
	btst	#6,INTREQR+1(a6)
	beq	report
	move.w	#$0040,INTREQ(a6)

* A cookie cut: where the mask A is set the bob B, elsewhere the background C.
	bsr	clear
	move.l	#$0fca0000,BLTCON0(a6)		A, B, C and D, D = A ? B : C
	move.l	#0,BLTCMOD(a6)			BLTCMOD and BLTBMOD
	move.l	#4,BLTAMOD(a6)			BLTAMOD 0, BLTDMOD 4
	move.l	#mask,BLTAPTH(a6)
	move.l	#bob,BLTBPTH(a6)
	move.l	#bg,BLTCPTH(a6)
	move.l	#dst,BLTDPTH(a6)
	move.w	#2<<6|2,BLTSIZE(a6)
	bsr	bwait
	moveq	#4,d6				4: the cookie cut
	lea	want2,a0
	bsr	check
	bne	report

* A copy shifted right by 4: each row's second word is masked to 0 by BLTALWM, so only the
* bits shifted out of the first word reach it, and nothing reaches the next row.
	bsr	clear
	move.l	#$49f00000,BLTCON0(a6)		ASH 4, A and D, D = A
	move.l	#$ffff0000,BLTAFWM(a6)		BLTAFWM $FFFF, BLTALWM 0
	move.w	#0,BLTAMOD(a6)
	move.w	#4,BLTDMOD(a6)
	move.l	#src3,BLTAPTH(a6)
	move.l	#dst,BLTDPTH(a6)
	move.w	#2<<6|2,BLTSIZE(a6)
	bsr	bwait
	moveq	#5,d6				5: the shifted copy
	lea	want3,a0
	bsr	check
	bne	report

* A descending copy: the pointers start at the last word and go down; BLTAFWM masks the
* first word processed in each row (the rightmost), BLTALWM the last.
	bsr	clear
	move.l	#$09f00002,BLTCON0(a6)		A and D, D = A; DESC
	move.l	#$fff00fff,BLTAFWM(a6)
	move.w	#0,BLTAMOD(a6)
	move.w	#4,BLTDMOD(a6)
	move.l	#src4+6,BLTAPTH(a6)
	move.l	#dst+8+2,BLTDPTH(a6)		the second row's second word
	move.w	#2<<6|2,BLTSIZE(a6)
	bsr	bwait
	moveq	#6,d6				6: the descending copy
	lea	want4,a0
	bsr	check
	bne	report

* A clear while the 68000 polls DMACONR, BLTPRI clear.
	bsr	fill
	bsr	bigclear
	move.w	d0,res_polls(a5)
	moveq	#7,d6				7: BZERO set after a clear
	btst	#13-8,DMACONR(a6)
	beq	report
	moveq	#8,d6				8: the block is clear
	bsr	cleared
	bne	report
	moveq	#9,d6				9: the first poll saw BBUSY set
	cmp.w	#2,res_polls(a5)
	blo	report

* The same with BLTPRI set: the 68000 still runs on the idle cycles.
	bsr	fill
	move.w	#$8400,DMACON(a6)		SET | BLTPRI
	bsr	bigclear
	move.w	#$0400,DMACON(a6)
	move.w	d0,res_nasty(a5)
	moveq	#10,d6				10: the block is clear
	bsr	cleared
	bne	report
	moveq	#11,d6				11: the 68000 polled during the blit
	cmp.w	#2,res_nasty(a5)
	blo	report

* A copy with BLTPRI set: every cycle is a channel's, and the 68000 waits for the end.
	move.w	#$8400,DMACON(a6)		SET | BLTPRI
	move.l	#$09f00000,BLTCON0(a6)		A and D, D = A
	move.l	#$ffffffff,BLTAFWM(a6)
	move.l	#0,BLTAMOD(a6)			BLTAMOD and BLTDMOD
	move.l	#big,BLTAPTH(a6)
	bsr	bigblit
	move.w	#$0400,DMACON(a6)
	move.w	d0,res_copy(a5)
	moveq	#12,d6				12: fewer polls than for the clears
	cmp.w	res_nasty(a5),d0
	bhs	report

	move.w	#$600d,d6
report	move.w	d6,res_status(a5)
.halt	bra.s	.halt

* Waits for the blitter: the first test of BBUSY can come too early.
bwait	btst	#14-8,DMACONR(a6)
.busy	btst	#14-8,DMACONR(a6)
	bne.s	.busy
	rts

* Clears the destination.
clear	lea	dst,a1
	moveq	#DSTW-1,d0
.loop	clr.w	(a1)+
	dbra	d0,.loop
	rts

* Compares the destination with the DSTW words at a0: Z set when they are equal.
check	lea	dst,a1
	moveq	#DSTW-1,d0
.loop	cmpm.w	(a0)+,(a1)+
	dbne	d0,.loop
	rts

* Fills the big block with ones.
fill	lea	big,a1
	move.w	#BIGW*BIGH/2-1,d0
	moveq	#-1,d1
.loop	move.l	d1,(a1)+
	dbra	d0,.loop
	rts

* Clears the big block with the blitter (D only, LF 0) and polls DMACONR until BBUSY clears:
* the number of polls in d0.
bigclear
	move.l	#$01000000,BLTCON0(a6)
	move.w	#0,BLTDMOD(a6)
* Runs the blit set up on the big block (D at its start) and polls as bigclear does.
bigblit	move.l	#big,BLTDPTH(a6)
	move.w	#BIGH<<6,BLTSIZE(a6)		width 0: 64 words
	moveq	#0,d0
.poll	addq.w	#1,d0
	btst	#14-8,DMACONR(a6)
	bne.s	.poll
	rts

* Z set when the big block is all zeros.
cleared	lea	big,a1
	move.w	#BIGW*BIGH/2-1,d0
.loop	tst.l	(a1)+
	dbne	d0,.loop
	rts

src1	dc.w	$1111,$2222,$3333,$4444,$5555,$6666
want1	dc.w	$1111,$2222,0,0,$3333,$4444,0,0,$5555,$6666,0,0,0,0,0,0

mask	dc.w	$ff00,$0ff0,$f0f0,$0000
bob	dc.w	$1234,$5678,$9abc,$def0
bg	dc.w	$aaaa,$5555,$ffff,$1357
want2	dc.w	$12aa,$5675,0,0,$9fbf,$1357,0,0,0,0,0,0,0,0,0,0

src3	dc.w	$abcd,$ffff,$1234,$ffff
want3	dc.w	$0abc,$d000,0,0,$0123,$4000,0,0,0,0,0,0,0,0,0,0

src4	dc.w	$1111,$2222,$3333,$4444
want4	dc.w	$0111,$2220,0,0,$0333,$4440,0,0,0,0,0,0,0,0,0,0

	section	buffers,bss_c
dst	ds.w	DSTW
big	ds.w	BIGW*BIGH
