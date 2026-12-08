* Reads the controllers once a frame, at the vertical blank, into a ring for the Rust test:
* each entry is JOY1DAT, JOY0DAT, CIA-A's PRA (the fire buttons are bits 7 and 6) and POTGOR,
* four words. After RING frames it stores $600D.

RESULT	equ	$10000
RING	equ	16				entries
CIAAPRA	equ	$bfe001

	rsreset
res_status	rs.w	1
res_count	rs.w	1			frames read so far
res_ring	rs.w	0

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	lea	RESULT,a5
	move.w	#$ffff,res_status(a5)
	clr.w	res_count(a5)
	lea	res_ring(a5),a4
	moveq	#RING-1,d7
.frame	move.w	#$0020,INTREQ(a6)		wait for the next vertical blank
.wait	move.w	INTREQR(a6),d0
	btst	#5,d0
	beq.s	.wait
	move.w	JOY1DAT(a6),(a4)+
	move.w	JOY0DAT(a6),(a4)+
	moveq	#0,d0
	move.b	CIAAPRA,d0
	move.w	d0,(a4)+
	move.w	POTGOR(a6),(a4)+
	addq.w	#1,res_count(a5)
	dbra	d7,.frame
	move.w	#$600d,res_status(a5)
.halt	bra.s	.halt
