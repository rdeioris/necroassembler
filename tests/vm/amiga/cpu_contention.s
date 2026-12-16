* The 68000's contention for the chip bus under bitplane DMA. Agnus gives the 68000 the
* colour clocks no DMA channel takes. The HRM has the 68000 on the even ones only, where
* bitplanes 1-4 fetch on odd ones and would cost it nothing; but the 68000's bus cycles start
* on any colour clock (an instruction's internal clocks move them by one), so four planes slow
* it a little and five and six, which take even ones too, more (as vAmiga measures it).
*
* For 0, 4, 5 and 6 low-res planes (the standard 320 x 256 window, every plane pointing at
* a cleared buffer) the program waits for line $40, runs 64 reads of chip RAM and stores
* the colour clocks they took (lines x 227 + h, from VHPOSR before and after). Each run
* starts from the vertical blank interrupt, which wakes the 68000 from STOP at the same
* point of the frame, so the runs differ only by the DMA.
*
* RESULT holds $600D when every check passes, otherwise the number of the first failing
* check; the four measurements follow.

RESULT	equ	$10000
ROW	equ	40
HEIGHT	equ	256

	rsreset
res_status	rs.w	1
res_planes0	rs.w	1		colour clocks for 64 reads with no planes
res_planes4	rs.w	1		4 planes
res_planes5	rs.w	1		5 planes
res_planes6	rs.w	1		6 planes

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
	move.l	#vertb,$6c			level 3

	move.w	#$2c81,DIWSTRT(a6)		the standard PAL window
	move.w	#$2cc1,DIWSTOP(a6)
	move.w	#$0038,DDFSTRT(a6)
	move.w	#$00d0,DDFSTOP(a6)
	move.w	#0,BPL1MOD(a6)
	move.w	#0,BPL2MOD(a6)
	move.w	#$8300,DMACON(a6)		SET | DMAEN | BPLEN
	move.w	#$c020,INTENA(a6)		SET | INTEN | VERTB

	lea	res_planes0(a5),a4
	moveq	#0,d7
	bsr.s	measure
	moveq	#4,d7
	bsr.s	measure
	moveq	#5,d7
	bsr.s	measure
	moveq	#6,d7
	bsr.s	measure

	moveq	#1,d6				1: four planes cost more than none
	move.w	res_planes0(a5),d0
	cmp.w	res_planes4(a5),d0
	bhs.s	.report
	moveq	#2,d6				2: five planes cost more than four
	move.w	res_planes4(a5),d0
	cmp.w	res_planes5(a5),d0
	bhs.s	.report
	moveq	#3,d6				3: six planes cost more than five
	move.w	res_planes5(a5),d0
	cmp.w	res_planes6(a5),d0
	bhs.s	.report
	move.w	#$600d,d6
.report	move.w	d6,res_status(a5)
.halt	bra.s	.halt

* Shows d7 low-res planes from the next frame and stores at (a4)+ the colour clocks that
* 64 reads of chip RAM take on line $40.
measure	move.w	d7,d0
	ror.w	#4,d0				BPU in bits 14-12
	or.w	#$0200,d0			COLOR
	move.w	d0,BPLCON0(a6)
	move.w	#$0020,INTREQ(a6)		no vertical blank pending
	stop	#$2000				until the next one

	move.l	#buffer,d0			every plane at the cleared buffer
	lea	BPL1PTH(a6),a1
	moveq	#6-1,d1
.ptr	move.l	d0,(a1)+			BPLxPTH, then BPLxPTL
	dbra	d1,.ptr
	lea	buffer,a0

.wait	move.l	VPOSR(a6),d0			V8 in bit 16, V7-V0 in bits 15-8
	and.l	#$1ff00,d0
	cmp.l	#$4000,d0
	bne.s	.wait

	move.w	VHPOSR(a6),d2
	moveq	#64-1,d1
.loop	move.w	(a0),d0
	dbra	d1,.loop
	move.w	VHPOSR(a6),d3

	moveq	#0,d4				lines between the two, x 227
	move.w	d3,d4
	lsr.w	#8,d4
	moveq	#0,d5
	move.w	d2,d5
	lsr.w	#8,d5
	sub.w	d5,d4
	mulu	#227,d4
	and.w	#$ff,d3				plus the difference in h
	and.w	#$ff,d2
	sub.w	d2,d3
	add.w	d3,d4
	move.w	d4,(a4)+
	rts

* Level 3: only VERTB is enabled. It wakes the 68000 from STOP.
vertb	move.w	#$0020,INTREQ+CUSTOM
	rte

	section	buffers,bss_c
buffer	ds.b	ROW*HEIGHT
