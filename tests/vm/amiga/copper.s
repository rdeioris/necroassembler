* The copper on its own: a list that writes COLOR00 at four beam positions and, at line $80,
* requests the copper interrupt (COPER) by a MOVE to INTREQ. The copper restarts the list from
* COP1LC at every vertical blank, so the interrupt comes once a frame, at about the same place.
*
* The program waits for a vertical blank, starts the copper, and counts three more frames.
* The level 3 handler stores VHPOSR as it starts on each COPER (for the reference checks) and,
* on each vertical blank, how many COPERs there have been so far. The handlers' positions differ
* by a few colour clocks from frame to frame: the interrupt acknowledge waits for the E clock,
* whose phase against the frame moves on each frame.
*
* RESULT holds $600D when every check passes, otherwise the number of the first failing
* check; the counts and the VHPOSR values follow.

RESULT	equ	$10000
MAXPOS	equ	8				VHPOSR values kept

	rsreset
res_status	rs.w	1
res_frames	rs.w	1			vertical blanks since the copper started
res_coper	rs.w	1			COPERs since the copper started
res_atvb	rs.w	4			res_coper at each vertical blank
res_vhpos	rs.w	MAXPOS			VHPOSR as the handler starts, per COPER

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	move.l	#super,$80			the TRAP #0 vector
	trap	#0				go on in supervisor mode
super	move.w	#$2700,sr
	lea	RESULT,a5
	move.w	#$ffff,res_status(a5)		not finished
	move.l	#level3,$6c

	move.w	#$c020,INTENA(a6)		SET | INTEN | VERTB
	stop	#$2000				until the next vertical blank

	move.w	#$2700,sr			the frame has just begun:
	moveq	#0,d0				nothing counted yet
	lea	res_frames(a5),a0
	moveq	#3+4+MAXPOS-1,d1
.clear	move.w	d0,(a0)+
	dbra	d1,.clear
	move.l	#copper,COP1LC(a6)		start the list now
	move.w	d0,COPJMP1(a6)
	move.w	#$8280,DMACON(a6)		SET | DMAEN | COPEN
	move.w	#$8010,INTENA(a6)		SET | COPER
	move.w	#$2000,sr

.frames	stop	#$2000				each interrupt is taken from STOP
	cmp.w	#3,res_frames(a5)
	blo.s	.frames
	move.w	#$2700,sr

	moveq	#1,d6				1: one COPER in each of the three frames
	cmp.w	#1,res_atvb(a5)
	bne.s	.report
	cmp.w	#2,res_atvb+2(a5)
	bne.s	.report
	cmp.w	#3,res_atvb+4(a5)
	bne.s	.report
	move.w	res_vhpos(a5),d0		the first handler's VHPOSR
	lea	res_vhpos(a5),a0
	moveq	#3-1,d2
.check	moveq	#2,d6				2: every handler starts on line $80
	move.w	(a0)+,d1
	move.w	d1,d3
	lsr.w	#8,d3
	cmp.w	#$80,d3
	bne.s	.report
	moveq	#3,d6				3: within 8 colour clocks of the first (the
	sub.w	d0,d1				E clock's phase moves from frame to frame)
	bpl.s	.abs
	neg.w	d1
.abs	cmp.w	#8,d1
	bhs.s	.report
	dbra	d2,.check
	move.w	#$600d,d6
.report	move.w	d6,res_status(a5)
.halt	bra.s	.halt

* Level 3: COPER and VERTB are enabled.
level3	movem.l	d0-d2/a0,-(sp)
	lea	RESULT,a0
	move.w	INTREQR+CUSTOM,d0
	btst	#4,d0				COPER
	beq.s	.vertb
	move.w	VHPOSR+CUSTOM,d1		where the beam is as the handler starts
	move.w	#$0010,INTREQ+CUSTOM
	move.w	res_coper(a0),d2
	cmp.w	#MAXPOS,d2
	bhs.s	.count
	add.w	d2,d2
	move.w	d1,res_vhpos(a0,d2.w)
.count	addq.w	#1,res_coper(a0)
.vertb	btst	#5,d0				VERTB
	beq.s	.done
	move.w	#$0020,INTREQ+CUSTOM
	move.w	res_frames(a0),d2
	cmp.w	#4,d2
	bhs.s	.frame
	add.w	d2,d2
	move.w	res_coper(a0),res_atvb(a0,d2.w)
.frame	addq.w	#1,res_frames(a0)
.done	movem.l	(sp)+,d0-d2/a0
	rte

* The list: it must be in chip RAM.
copper	dc.w	COLOR00,$0f00			as the frame starts
	dc.w	$4007,$fffe,COLOR00,$00f0	line $40
	dc.w	$6051,$fffe,COLOR00,$000f	line $60, h $50
	dc.w	$8007,$fffe,INTREQ,$8010	line $80: SET | COPER
	dc.w	$a0d1,$fffe,COLOR00,$0fff	line $a0, h $d0
	dc.w	$ffff,$fffe			the end
