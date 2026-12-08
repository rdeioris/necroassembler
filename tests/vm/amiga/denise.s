* Denise draws five scenes, one a frame, for the Rust test to check in the frame buffer:
*
* 1. a bar chart in 4 planes: 16 bars one word apart, 12 pixels wide, bar n in colour n and
*    16 x (n + 1) lines tall, standing on the window's last line;
* 2. an extra half-brite gradient in 6 planes: colour indexes 0-63 left to right, 5 pixels each;
* 3. a hold-and-modify ramp in 6 planes: COLOR01 (black), red up to 15, green up to 15, blue up
*    to 15 (white), then red back down to 0 (cyan), 5 pixels a step;
* 4. dual playfield: a rectangle in playfield 1 (colour 3) overlapping one in playfield 2
*    (colour 2, COLOR10); the copper sets PF2PRI half way down, so playfield 2 comes in front;
* 5. no planes, and a copper split: COLOR00 blue, then red from WAIT line $80, h $80.
*
* Each scene is a copper list that sets every register it needs at the top of the frame. The
* 68000 builds the planes, then at each vertical blank points COP1LC at the next list (the copper
* starts it at the next frame) and stores at res_shown the number of the scene the frame now
* starting shows (1-5; 0 before the first). The 68000 checks nothing: RESULT holds $600D once
* the five frames have been shown.

RESULT	equ	$10000
ROW	equ	40				bytes a line: 320 pixels
LINES	equ	256
PLANE	equ	ROW*LINES

	rsreset
res_status	rs.w	1
res_shown	rs.w	1			the scene the running frame shows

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
	clr.w	res_shown(a5)
	move.l	#vertb,$6c			level 3

	bsr	build
	move.l	#bars,d0			the lists' plane pointers
	lea	lbars_pt,a0
	moveq	#4,d1
	move.l	#PLANE,d2
	bsr	setpt
	move.l	#ehbrow,d0
	lea	lehb_pt,a0
	moveq	#6,d1
	moveq	#ROW,d2
	bsr	setpt
	move.l	#hamrow,d0
	lea	lham_pt,a0
	moveq	#6,d1
	moveq	#ROW,d2
	bsr	setpt
	move.l	#dual,d0
	lea	ldual_pt,a0
	moveq	#4,d1
	move.l	#PLANE,d2
	bsr	setpt

	move.w	#$2c81,DIWSTRT(a6)		the standard PAL window
	move.w	#$2cc1,DIWSTOP(a6)
	move.w	#$0038,DDFSTRT(a6)
	move.w	#$00d0,DDFSTOP(a6)
	move.l	#lblank,COP1LC(a6)
	move.w	d0,COPJMP1(a6)
	move.w	#$8380,DMACON(a6)		SET | DMAEN | BPLEN | COPEN
	move.w	#$c020,INTENA(a6)		SET | INTEN | VERTB

	lea	lists,a4
	moveq	#0,d6				the scene the next frame shows
.next	stop	#$2000				until the next vertical blank
	move.w	d6,res_shown(a5)
	move.l	(a4)+,d0
	beq.s	.done
	move.l	d0,COP1LC(a6)			the next frame's list
	addq.w	#1,d6
	bra.s	.next
.done	move.l	#lblank,COP1LC(a6)
	move.w	#$600d,res_status(a5)
.halt	bra.s	.halt

* Points the BPLxPTH/BPLxPTL moves at a0 (d1 planes) at d0, d0 + d2, d0 + 2 x d2...
setpt	subq.w	#1,d1
.plane	swap	d0
	move.w	d0,2(a0)			BPLxPTH's value
	swap	d0
	move.w	d0,6(a0)			BPLxPTL's
	addq.l	#8,a0
	add.l	d2,d0
	dbra	d1,.plane
	rts

* The planes: the bars, the two one-line rows and the dual playfield's rectangles.
build	moveq	#1,d7				bar n, 1-15 (bar 0 is colour 0)
.bar	moveq	#0,d6				plane
.bplane	btst	d6,d7
	beq.s	.bskip
	lea	bars,a0
	move.l	#PLANE,d0
	mulu	d6,d0
	adda.l	d0,a0
	move.w	d7,d0				word 2 + n
	addq.w	#2,d0
	moveq	#1,d1
	move.w	d7,d3				16 x (n + 1) lines
	addq.w	#1,d3
	lsl.w	#4,d3
	move.w	#LINES,d2			on the last line
	sub.w	d3,d2
	move.w	#$fff0,d4
	bsr	rect
.bskip	addq.w	#1,d6
	cmp.w	#4,d6
	blo.s	.bplane
	addq.w	#1,d7
	cmp.w	#16,d7
	blo.s	.bar

	lea	ehbrow,a0
	lea	ehbidx,a2
	bsr	row
	lea	hamrow,a0
	lea	hamidx,a2
	bsr	row

	lea	dual,a0				playfield 1, colour 3: planes 1 and 3
	bsr.s	rect1
	lea	dual+2*PLANE,a0
	bsr.s	rect1
	lea	dual+3*PLANE,a0			playfield 2, colour 2: plane 4
	moveq	#8,d0				words 8-17, lines 96-223
	moveq	#10,d1
	moveq	#96,d2
	move.w	#128,d3
	moveq	#-1,d4
	bra.s	rect

* Playfield 1's rectangle in the plane at a0: words 2-11, lines 32-159.
rect1	moveq	#2,d0
	moveq	#10,d1
	moveq	#32,d2
	move.w	#128,d3
	moveq	#-1,d4

* Fills a rectangle of the plane at a0 with the word d4: d1 words from word d0, d3 lines from
* line d2.
rect	mulu	#ROW,d2
	adda.l	d2,a0
	add.w	d0,d0
	adda.w	d0,a0
	subq.w	#1,d3
.line	move.l	a0,a1
	move.w	d1,d5
	subq.w	#1,d5
.word	move.w	d4,(a1)+
	dbra	d5,.word
	adda.w	#ROW,a0
	dbra	d3,.line
	rts

* Fills the one-line row at a0 (6 planes, ROW bytes apart): pixel x takes the colour index
* at (a2, x / 5).
row	moveq	#0,d0
.px	moveq	#0,d1
	move.w	d0,d1
	divu	#5,d1
	move.b	(a2,d1.w),d1
	bsr.s	paint
	addq.w	#1,d0
	cmp.w	#320,d0
	blo.s	.px
	rts

* Sets pixel d0 of the row at a0 to colour index d1 (bits 0-5).
paint	move.w	d0,d2
	lsr.w	#3,d2
	move.w	d0,d3				bit 7 - (x & 7)
	not.w	d3
	and.w	#7,d3
	lea	(a0,d2.w),a1
	moveq	#0,d4
.plane	btst	d4,d1
	beq.s	.skip
	bset	d3,(a1)
.skip	lea	ROW(a1),a1
	addq.w	#1,d4
	cmp.w	#6,d4
	blo.s	.plane
	rts

* Level 3: only VERTB is enabled. It wakes the 68000 from STOP.
vertb	move.w	#$0020,INTREQ+CUSTOM
	rte

* The scenes' lists, in order, then 0.
lists	dc.l	lbars,lehb,lham,ldual,lsplit,0

ehbidx
	dc.b	$00,$01,$02,$03,$04,$05,$06,$07,$08,$09,$0a,$0b,$0c,$0d,$0e,$0f
	dc.b	$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$1a,$1b,$1c,$1d,$1e,$1f
	dc.b	$20,$21,$22,$23,$24,$25,$26,$27,$28,$29,$2a,$2b,$2c,$2d,$2e,$2f
	dc.b	$30,$31,$32,$33,$34,$35,$36,$37,$38,$39,$3a,$3b,$3c,$3d,$3e,$3f
hamidx
	dc.b	$01,$21,$22,$23,$24,$25,$26,$27,$28,$29,$2a,$2b,$2c,$2d,$2e,$2f
	dc.b	$30,$31,$32,$33,$34,$35,$36,$37,$38,$39,$3a,$3b,$3c,$3d,$3e,$3f
	dc.b	$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$1a,$1b,$1c,$1d,$1e,$1f
	dc.b	$2f,$2e,$2d,$2c,$2b,$2a,$29,$28,$27,$26,$25,$24,$23,$22,$21,$20

* The copper lists: they must be in chip RAM.
lblank	dc.w	BPLCON0,$0200,COLOR00,$000
	dc.w	$ffff,$fffe

* 1: the bar chart, 4 planes.
lbars	dc.w	BPLCON0,$4200,BPLCON1,0,BPLCON2,0,BPL1MOD,0,BPL2MOD,0
	dc.w	COLOR00,$112,COLOR01,$f00,COLOR02,$0f0,COLOR03,$00f
	dc.w	COLOR04,$ff0,COLOR05,$0ff,COLOR06,$f0f,COLOR07,$f80
	dc.w	COLOR08,$8f0,COLOR09,$08f,COLOR10,$f08,COLOR11,$80f
	dc.w	COLOR12,$0f8,COLOR13,$888,COLOR14,$fff,COLOR15,$444
lbars_pt
	dc.w	BPL1PTH,0,BPL1PTL,0
	dc.w	BPL2PTH,0,BPL2PTL,0
	dc.w	BPL3PTH,0,BPL3PTL,0
	dc.w	BPL4PTH,0,BPL4PTL,0
	dc.w	$ffff,$fffe

* 2: the extra half-brite gradient, 6 planes, one line shown on every line.
lehb	dc.w	BPLCON0,$6200,BPLCON1,0,BPLCON2,0,BPL1MOD,-ROW,BPL2MOD,-ROW
	dc.w	COLOR00,$000,COLOR01,$00f,COLOR02,$110,COLOR03,$11f
	dc.w	COLOR04,$220,COLOR05,$22f,COLOR06,$330,COLOR07,$33f
	dc.w	COLOR08,$440,COLOR09,$44f,COLOR10,$550,COLOR11,$55f
	dc.w	COLOR12,$660,COLOR13,$66f,COLOR14,$770,COLOR15,$77f
	dc.w	COLOR16,$880,COLOR17,$88f,COLOR18,$990,COLOR19,$99f
	dc.w	COLOR20,$aa0,COLOR21,$aaf,COLOR22,$bb0,COLOR23,$bbf
	dc.w	COLOR24,$cc0,COLOR25,$ccf,COLOR26,$dd0,COLOR27,$ddf
	dc.w	COLOR28,$ee0,COLOR29,$eef,COLOR30,$ff0,COLOR31,$fff
lehb_pt
	dc.w	BPL1PTH,0,BPL1PTL,0
	dc.w	BPL2PTH,0,BPL2PTL,0
	dc.w	BPL3PTH,0,BPL3PTL,0
	dc.w	BPL4PTH,0,BPL4PTL,0
	dc.w	BPL5PTH,0,BPL5PTL,0
	dc.w	BPL6PTH,0,BPL6PTL,0
	dc.w	$ffff,$fffe

* 3: the HAM ramp, 6 planes, one line shown on every line.
lham	dc.w	BPLCON0,$6a00,BPLCON1,0,BPLCON2,0,BPL1MOD,-ROW,BPL2MOD,-ROW
	dc.w	COLOR00,$024,COLOR01,$000
lham_pt
	dc.w	BPL1PTH,0,BPL1PTL,0
	dc.w	BPL2PTH,0,BPL2PTL,0
	dc.w	BPL3PTH,0,BPL3PTL,0
	dc.w	BPL4PTH,0,BPL4PTL,0
	dc.w	BPL5PTH,0,BPL5PTL,0
	dc.w	BPL6PTH,0,BPL6PTL,0
	dc.w	$ffff,$fffe

* 4: dual playfield, 4 planes; PF2PRI from the window's line 128.
ldual	dc.w	BPLCON0,$4600,BPLCON1,0,BPLCON2,0,BPL1MOD,0,BPL2MOD,0
	dc.w	COLOR00,$222,COLOR03,$f80,COLOR10,$08f
ldual_pt
	dc.w	BPL1PTH,0,BPL1PTL,0
	dc.w	BPL2PTH,0,BPL2PTL,0
	dc.w	BPL3PTH,0,BPL3PTL,0
	dc.w	BPL4PTH,0,BPL4PTL,0
	dc.w	$ac07,$fffe,BPLCON2,$0040
	dc.w	$ffff,$fffe

* 5: no planes; COLOR00 blue, then red from line $80, h $80.
lsplit	dc.w	BPLCON0,$0200,COLOR00,$00f
	dc.w	$8081,$fffe,COLOR00,$f00
	dc.w	$ffff,$fffe

	section	buffers,bss_c
bars	ds.b	4*PLANE
dual	ds.b	4*PLANE
ehbrow	ds.b	6*ROW
hamrow	ds.b	6*ROW
