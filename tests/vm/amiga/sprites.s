* Sprites over one bitplane, for the Rust test to check in the frame buffer, and the collisions
* they make, which the 68000 stores:
*
* - a row of all eight sprites on lines $40-$47, sprite n at HSTART $a0 + 24n, the same
*   8-line image (colours 1-3 and transparent pixels) in its pair's colours;
* - sprite 0 used again further down its list: lines $80-$8f at HSTART $d8, colour 1, over the
*   left edge of the playfield's rectangle (pixels $e1-$120, lines $7c-$a3);
* - sprite 2 used again: lines $88-$97 at HSTART $d4, colour 2, under sprite 0 and the
*   rectangle: BPLCON2 puts the playfield behind pair 0 and in front of pairs 1-3;
* - sprites 6 and 7 used again as an attached pair: lines $b0-$bf at HSTART $140, pixel c in
*   colour 16 + c (column 0 transparent).
*
* The 68000 reads CLXDAT once a frame at the vertical blank and stores two frames' worth:
* res_clx1 with CLXCON $00c3 (planes 1 and 2 enabled, both must be 1: plane 2 never is),
* res_clx2 with CLXCON 0 (every pixel matches), then res_clx3, CLXDAT read again at once
* (the first read cleared it). RESULT holds $600D when it has stored them.

RESULT	equ	$10000
ROW	equ	40				bytes a line: 320 pixels
LINES	equ	256
LIST	equ	128				bytes for each sprite's list

	rsreset
res_status	rs.w	1
res_clx1	rs.w	1
res_clx2	rs.w	1
res_clx3	rs.w	1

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

	bsr	build
	bsr	rect
	move.l	#plane,d0			the list's pointers
	lea	clist_bpl,a0
	moveq	#1,d1
	moveq	#0,d2
	bsr	setpt
	move.l	#sprites,d0
	lea	clist_spr,a0
	moveq	#8,d1
	move.l	#LIST,d2
	bsr	setpt

	move.w	#$2c81,DIWSTRT(a6)		the standard PAL window
	move.w	#$2cc1,DIWSTOP(a6)
	move.w	#$0038,DDFSTRT(a6)
	move.w	#$00d0,DDFSTOP(a6)
	move.l	#clist,COP1LC(a6)
	move.w	d0,COPJMP1(a6)
	move.w	#$00c3,CLXCON(a6)		ENBP1, ENBP2, MVBP1, MVBP2
	move.w	#$83a0,DMACON(a6)		SET | DMAEN | BPLEN | COPEN | SPREN

	bsr	frame
	bsr	frame
	move.w	CLXDAT(a6),d0			clears what the first frames collected
	bsr	frame
	move.w	CLXDAT(a6),res_clx1(a5)
	move.w	#0,CLXCON(a6)			nothing enabled: the planes always match
	bsr	frame
	move.w	CLXDAT(a6),res_clx2(a5)
	move.w	CLXDAT(a6),res_clx3(a5)
	move.w	#$600d,res_status(a5)
.halt	bra.s	.halt

* Waits for the next vertical blank.
frame	move.w	#$0020,INTREQ(a6)
.wait	move.w	INTREQR(a6),d0
	btst	#5,d0
	beq.s	.wait
	rts

* Points the xxxPTH/xxxPTL moves at a0 (d1 of them) at d0, d0 + d2, d0 + 2 x d2...
setpt	subq.w	#1,d1
.ptr	swap	d0
	move.w	d0,2(a0)			xxxPTH's value
	swap	d0
	move.w	d0,6(a0)			xxxPTL's
	addq.l	#8,a0
	add.l	d2,d0
	dbra	d1,.ptr
	rts

* The playfield: a rectangle in plane 1, words 6-9 of lines 80-119.
rect	lea	plane+80*ROW+12,a0
	moveq	#40-1,d0
.line	move.l	#-1,(a0)
	move.l	#-1,4(a0)
	lea	ROW(a0),a0
	dbra	d0,.line
	rts

* The eight sprite lists, LIST bytes apart from sprites.
build	lea	ends,a3
	moveq	#0,d7				sprite n
.row	lea	sprites,a0
	move.w	d7,d0
	mulu	#LIST,d0
	adda.l	d0,a0
	move.w	#$40,d0				lines $40-$47
	move.w	d7,d1				at $a0 + 24n
	mulu	#24,d1
	add.w	#$a0,d1
	moveq	#8,d2
	moveq	#0,d3
	bsr	ctl
	lea	rowimg,a1
	moveq	#8-1,d2
.copy	move.l	(a1)+,(a0)+
	dbra	d2,.copy
	move.l	a0,(a3)+			where the list goes on
	addq.w	#1,d7
	cmp.w	#8,d7
	blo.s	.row

	move.l	ends,a0				sprite 0 again: colour 1
	move.w	#$80,d0
	move.w	#$d8,d1
	moveq	#16,d2
	moveq	#0,d3
	bsr	ctl
	move.w	#$ffff,d4
	moveq	#0,d5
	bsr	fill
	move.l	a0,ends

	move.l	ends+2*4,a0			sprite 2 again: colour 2
	move.w	#$88,d0
	move.w	#$d4,d1
	moveq	#16,d2
	moveq	#0,d3
	bsr	ctl
	moveq	#0,d4
	move.w	#$ffff,d5
	bsr	fill
	move.l	a0,ends+2*4

	move.l	ends+6*4,a0			sprite 6 again: bits 1-0 of the column
	move.w	#$b0,d0
	move.w	#$140,d1
	moveq	#16,d2
	moveq	#0,d3
	bsr	ctl
	move.w	#$5555,d4
	move.w	#$3333,d5
	bsr	fill
	move.l	a0,ends+6*4

	move.l	ends+7*4,a0			sprite 7 again, attached: bits 3-2
	move.w	#$b0,d0
	move.w	#$140,d1
	moveq	#16,d2
	move.w	#$80,d3				ATT
	bsr	ctl
	move.w	#$0f0f,d4
	move.w	#$00ff,d5
	bsr	fill
	move.l	a0,ends+7*4

	lea	ends,a3				every list ends with two zero words
	moveq	#8-1,d7
.end	move.l	(a3)+,a0
	clr.l	(a0)
	dbra	d7,.end
	rts

* Puts a use's control words at a0: lines d0 to d0 + d2 - 1 (below $100), HSTART d1, CTL's
* ATT bit in d3.
ctl	move.w	d0,d4				POS: VSTART, HSTART bits 8-1
	lsl.w	#8,d4
	move.w	d1,d5
	lsr.w	#1,d5
	or.w	d5,d4
	move.w	d4,(a0)+
	move.w	d0,d4				CTL: VSTOP, ATT, HSTART bit 0
	add.w	d2,d4
	lsl.w	#8,d4
	move.w	d1,d5
	and.w	#1,d5
	or.w	d5,d4
	or.w	d3,d4
	move.w	d4,(a0)+
	rts

* Puts d2 lines of DATA d4 and DATB d5 at a0.
fill	move.w	d2,d6
	subq.w	#1,d6
.line	move.w	d4,(a0)+
	move.w	d5,(a0)+
	dbra	d6,.line
	rts

* The row's image: DATA, DATB for each of its 8 lines.
rowimg	dc.w	$ffff,$0000			colour 1
	dc.w	$c003,$0000			its edges
	dc.w	$c003,$3ffc			colour 2 inside
	dc.w	$c003,$3ffc
	dc.w	$ffff,$ffff			colour 3
	dc.w	$0000,$ffff			colour 2
	dc.w	$f0f0,$0f0f			1 and 2, 4 pixels each
	dc.w	$aaaa,$0000			colour 1 every other pixel

* The copper list: it must be in chip RAM.
clist	dc.w	BPLCON0,$1200,BPLCON1,0,BPLCON2,$0009,BPL1MOD,0
	dc.w	COLOR00,$112,COLOR01,$468
	dc.w	COLOR16,$c00,COLOR17,$f00,COLOR18,$0f0,COLOR19,$00f
	dc.w	COLOR20,$0c0,COLOR21,$ff0,COLOR22,$0ff,COLOR23,$f0f
	dc.w	COLOR24,$00c,COLOR25,$f80,COLOR26,$8f0,COLOR27,$08f
	dc.w	COLOR28,$cc0,COLOR29,$fff,COLOR30,$888,COLOR31,$444
clist_bpl
	dc.w	BPL1PTH,0,BPL1PTL,0
clist_spr
	dc.w	SPR0PTH,0,SPR0PTL,0
	dc.w	SPR1PTH,0,SPR1PTL,0
	dc.w	SPR2PTH,0,SPR2PTL,0
	dc.w	SPR3PTH,0,SPR3PTL,0
	dc.w	SPR4PTH,0,SPR4PTL,0
	dc.w	SPR5PTH,0,SPR5PTL,0
	dc.w	SPR6PTH,0,SPR6PTL,0
	dc.w	SPR7PTH,0,SPR7PTL,0
	dc.w	$ffff,$fffe

	section	buffers,bss_c
plane	ds.b	ROW*LINES
sprites	ds.b	8*LIST
ends	ds.l	8				where each list goes on
