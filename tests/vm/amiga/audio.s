* Paula's four channels by audio DMA: each loops the same 32-byte waveform (16 words a block)
* at its own period and volume for five frames, while a level 4 handler counts channel 0's
* blocks: AUD0 comes as each block starts, once its location and length have been copied.
* The Rust test hashes the samples Paula makes and checks the count.
*
*	channel	period	volume
*	0	214	64	left
*	1	254	48	right
*	2	320	32	right
*	3	428	16	left
*
* First ADKCON is written and read back through ADKCONR (check 1). RESULT holds $600D when
* every check passes, otherwise the number of the first failing check; the block count and
* the frames follow.

RESULT	equ	$10000
FRAMES	equ	5

	rsreset
res_status	rs.w	1
res_blocks	rs.w	1			AUD0s while the channels played
res_frames	rs.w	1			vertical blanks they played for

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
	clr.w	res_blocks(a5)
	clr.w	res_frames(a5)
	move.l	#level4,$70

	moveq	#1,d6				1: ADKCONR reads ADKCON back
	move.w	#$7fff,ADKCON(a6)		clear every bit
	move.w	#$8011,ADKCON(a6)		SET | USE0P1 | USE0V1
	move.w	ADKCONR(a6),d0
	cmp.w	#$0011,d0
	bne.w	.report
	move.w	#$00ff,ADKCON(a6)		no channel modulates another

	lea	AUD0LC(a6),a0			the channels' registers, 16 bytes apart
	lea	settings,a1
	moveq	#4-1,d1
.chan	move.l	#wave,(a0)			AUDxLC
	move.w	#16,4(a0)			AUDxLEN: 16 words
	move.w	(a1)+,6(a0)			AUDxPER
	move.w	(a1)+,8(a0)			AUDxVOL
	lea	16(a0),a0
	dbra	d1,.chan

	bsr	frame				start on a frame
	move.w	#$c080,INTENA(a6)		SET | INTEN | AUD0
	move.w	#$820f,DMACON(a6)		SET | DMAEN | AUD0EN-AUD3EN
	move.w	#$2000,sr
.frames	bsr	frame
	addq.w	#1,res_frames(a5)
	cmp.w	#FRAMES,res_frames(a5)
	blo.s	.frames
	move.w	#$000f,DMACON(a6)		the channels stop
	move.w	#$2700,sr

	moveq	#2,d6				2: AUD0 came for the blocks
	tst.w	res_blocks(a5)
	beq.s	.report
	move.w	#$600d,d6
.report	move.w	d6,res_status(a5)
.halt	bra.s	.halt

* Waits for the next vertical blank.
frame	move.w	#$0020,INTREQ(a6)
.wait	move.w	INTREQR(a6),d0
	btst	#5,d0
	beq.s	.wait
	rts

* Level 4: AUD0 only is enabled.
level4	move.w	#$0080,INTREQ+CUSTOM
	addq.w	#1,RESULT+res_blocks
	rte

* Period, volume for each channel.
settings	dc.w	214,64,254,48,320,32,428,16

* The waveform: a ramp up, a step, a ramp down; it must be in chip RAM.
wave	dc.b	0,16,32,48,64,80,96,112,127,112,96,80,64,48,32,16
	dc.b	0,-16,-32,-48,-64,-80,-96,-112,-128,-112,-96,-80,-64,-48,-32,-16
