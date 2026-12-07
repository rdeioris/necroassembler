* Blitter: three balls bouncing over a brick wall, drawn as bobs with cookie-cut blits.
* The blitter clears memory, copies blocks and combines up to three sources through a
* logic function (the minterm) into a destination, by DMA, while the CPU waits or works.
* At start-up it clears the screen, copies a brick tile all over the background and
* clears a band for the title; every frame it puts back the background behind each
* ball (a copy) and draws the balls at their new places (a cookie cut).
*
*	necro -t amiga -o blitter.exe examples/amiga/blitter.s
*
* A blit works on a rectangle of words: BLTSIZE = height << 6 | width in words, and
* writing it starts the blit. Each channel (A, B, C sources, D destination) has a pointer
* and a modulo, the bytes added at the end of each line to reach the next one (the
* bitmap's width minus the rectangle's). BLTCON0 says which channels are used (bits
* 11-8: A B C D) and the minterm (bits 7-0), the truth table of D: bit n of the minterm
* is D for A, B, C = the bits of n (A is bit 2). So:
*	$00	D = 0				clear (only D enabled)
*	$F0	D = A				copy
*	$CA	D = A ? B : C			cookie cut: where the mask A is set the bob
*						B, elsewhere the background C
* A and B can be shifted right by 0-15 pixels (bits 15-12 of BLTCON0 and BLTCON1), which
* places a bob at any pixel; the bits shifted out of a word go into the next one, so the
* bob is stored one word wider than it is, and BLTALWM masks A's last word.
*
* The screen is interleaved: each line holds the line of plane 1, then plane 2, then
* plane 3 (40 bytes each), and BPLxMOD = 80 skips the other two planes. A rectangle of
* all three planes is then a single blit 3 times as high, and so are the bob and its mask.

ROW		equ	40			bytes of a line of one plane
PLANES		equ	3
LINE		equ	ROW*PLANES		bytes of a screen line, all planes
HEIGHT		equ	256
BOB_W		equ	3			words: 32 pixels and one for the shift
BOB_H		equ	32
NBOBS		equ	3

	rsreset					one ball
b_x		rs.w	1
b_y		rs.w	1
b_dx		rs.w	1
b_dy		rs.w	1
b_offset	rs.l	1			where it was drawn, from the screen's start
b_size		rs.w	0

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	move.w	#$8240,DMACON(a6)		SET | DMAEN | BLTEN: the blitter's DMA

* Clear: only D, minterm 0. The whole screen, 768 lines (256 x 3 planes) of 20 words.
	bsr	bwait
	move.l	#$01000000,BLTCON0(a6)		BLTCON0 = $0100 (D, LF 0), BLTCON1 = 0
	clr.w	BLTDMOD(a6)
	move.l	#screen,BLTDPTH(a6)
	move.w	#(HEIGHT*PLANES)<<6|ROW/2,BLTSIZE(a6)	go

* Copy: A to D, minterm $F0. The 32x16 brick tile, 10 x 16 times, into the background.
	bsr	bwait
	move.l	#$09f00000,BLTCON0(a6)		A and D, D = A
	move.l	#$ffffffff,BLTAFWM(a6)		no masking (BLTAFWM and BLTALWM)
	clr.w	BLTAMOD(a6)			the tile's lines follow each other
	move.w	#ROW-4,BLTDMOD(a6)		the background's are 40 bytes apart
	lea	bg,a0
	moveq	#HEIGHT/16-1,d1
.tilerow
	moveq	#ROW/4-1,d0
.tile	bsr	bwait				the pointers move during a blit: wait
	move.l	#tile,BLTAPTH(a6)		before setting them again
	move.l	a0,BLTDPTH(a6)
	move.w	#(16*PLANES)<<6|2,BLTSIZE(a6)
	addq.l	#4,a0
	dbra	d0,.tile
	lea	16*LINE-ROW(a0),a0
	dbra	d1,.tilerow

* Clear again, a band of 16 lines for the title: the rows are whole, so no modulo.
	bsr	bwait
	move.l	#$01000000,BLTCON0(a6)
	clr.w	BLTDMOD(a6)
	move.l	#bg+6*LINE,BLTDPTH(a6)
	move.w	#(16*PLANES)<<6|ROW/2,BLTSIZE(a6)
	bsr	bwait
	lea	title,a0			the CPU prints into it
	lea	bg+10*LINE+4,a1
	bsr	print

* Copy the finished background to the screen: one blit.
	move.l	#$09f00000,BLTCON0(a6)
	clr.l	BLTDMOD(a6)			BLTDMOD (and BLTCDAT next to it): 0
	move.l	#bg,BLTAPTH(a6)
	move.l	#screen,BLTDPTH(a6)
	move.w	#(HEIGHT*PLANES)<<6|ROW/2,BLTSIZE(a6)

* The ball's mask: set wherever any plane is, repeated for each plane's line.
	lea	ball,a0
	lea	mask,a1
	moveq	#BOB_H*BOB_W-1,d0		each line, each word
	moveq	#0,d2				d2 = word in the line
.mask	move.w	(a0),d1
	or.w	BOB_W*2(a0),d1
	or.w	BOB_W*4(a0),d1
	move.w	d1,(a1)
	move.w	d1,BOB_W*2(a1)
	move.w	d1,BOB_W*4(a1)
	addq.l	#2,a0
	addq.l	#2,a1
	addq.w	#1,d2
	cmp.w	#BOB_W,d2			after the 3 words of plane 1, skip
	bne.s	.same				the other two planes' lines
	moveq	#0,d2
	lea	BOB_W*4(a0),a0
	lea	BOB_W*4(a1),a1
.same	dbra	d0,.mask

	lea	planeptrs,a0			the three planes, a line apart
	move.l	#screen,d0
	moveq	#PLANES-1,d1
.ptr	swap	d0
	move.w	d0,2(a0)
	swap	d0
	move.w	d0,6(a0)
	addq.l	#8,a0
	add.l	#ROW,d0
	dbra	d1,.ptr
	move.l	#copper,COP1LC(a6)
	move.w	d0,COPJMP1(a6)
	move.w	#$83c0,DMACON(a6)		SET | DMAEN | BPLEN | COPEN | BLTEN

loop	bsr	wait_frame			below the display: draw while the beam
	bsr	restore				is not showing the screen
	bsr	move
	bsr	draw
	bra.s	loop

* Puts back the background where each ball was: a copy of 3 words x 96 lines from the
* background to the screen, at the same place in both.
restore	lea	bobs,a2
	moveq	#NBOBS-1,d7
	bsr	bwait
	move.l	#$09f00000,BLTCON0(a6)		A to D
	move.l	#$ffffffff,BLTAFWM(a6)
	move.w	#ROW-BOB_W*2,BLTAMOD(a6)	34: from the end of one plane line
	move.w	#ROW-BOB_W*2,BLTDMOD(a6)	to the start of the next
.bob	move.l	b_offset(a2),d0
	bsr	bwait
	move.l	#bg,d1
	add.l	d0,d1
	move.l	d1,BLTAPTH(a6)
	add.l	#screen,d0
	move.l	d0,BLTDPTH(a6)
	move.w	#(BOB_H*PLANES)<<6|BOB_W,BLTSIZE(a6)
	lea	b_size(a2),a2
	dbra	d7,.bob
	rts

* Moves the balls, bouncing off the edges.
move	lea	bobs,a2
	moveq	#NBOBS-1,d7
.bob	move.w	b_x(a2),d0
	add.w	b_dx(a2),d0
	bmi.s	.xturn
	cmp.w	#320-32,d0
	ble.s	.xok
.xturn	neg.w	b_dx(a2)
	move.w	b_x(a2),d0
.xok	move.w	d0,b_x(a2)
	move.w	b_y(a2),d0
	add.w	b_dy(a2),d0
	cmp.w	#26,d0				not over the title
	blt.s	.yturn
	cmp.w	#HEIGHT-BOB_H,d0
	ble.s	.yok
.yturn	neg.w	b_dy(a2)
	move.w	b_y(a2),d0
.yok	move.w	d0,b_y(a2)
	lea	b_size(a2),a2
	dbra	d7,.bob
	rts

* Draws the balls: A = the mask, B = the ball, C = the screen, D = the screen, minterm
* $CA, A and B shifted by x % 16.
draw	lea	bobs,a2
	moveq	#NBOBS-1,d7
	bsr	bwait
	move.l	#$ffff0000,BLTAFWM(a6)		the mask's last word: none of it
	clr.l	BLTBMOD(a6)			BLTBMOD and BLTAMOD: the ball's lines
*						follow each other
	move.w	#ROW-BOB_W*2,BLTCMOD(a6)
	move.w	#ROW-BOB_W*2,BLTDMOD(a6)
.bob	move.w	b_y(a2),d0			offset: y * 120 + (x / 16) * 2
	mulu	#LINE,d0
	move.w	b_x(a2),d1
	move.w	d1,d2
	lsr.w	#4,d1
	add.w	d1,d1
	ext.l	d1
	add.l	d1,d0
	move.l	d0,b_offset(a2)
	add.l	#screen,d0
	and.w	#15,d2				the shift, in bits 15-12
	ror.w	#4,d2
	move.w	d2,d1
	or.w	#$0fca,d1			A B C D, D = A ? B : C
	bsr	bwait
	move.w	d1,BLTCON0(a6)
	move.w	d2,BLTCON1(a6)			B's shift
	move.l	#mask,BLTAPTH(a6)
	move.l	#ball,BLTBPTH(a6)
	move.l	d0,BLTCPTH(a6)
	move.l	d0,BLTDPTH(a6)
	move.w	#(BOB_H*PLANES)<<6|BOB_W,BLTSIZE(a6)
	lea	b_size(a2),a2
	dbra	d7,.bob
	rts

* Waits for the blitter to finish: DMACONR bit 14 (BBUSY), bit 6 of its first byte.
* The first test is a dummy: right after a blit starts, the bit may not be set yet.
bwait	btst	#14-8,DMACONR(a6)
.busy	btst	#14-8,DMACONR(a6)
	bne.s	.busy
	rts

* Waits for line 300, the first below the display.
wait_frame
.leave	move.l	VPOSR(a6),d0
	and.l	#$1ff00,d0
	cmp.l	#300<<8,d0
	beq.s	.leave
.wait	move.l	VPOSR(a6),d0
	and.l	#$1ff00,d0
	cmp.l	#300<<8,d0
	bne.s	.wait
	rts

* Prints the text at a0 in colour 3 (planes 1 and 2) at a1 in the interleaved background.
print	moveq	#0,d0
	move.b	(a0)+,d0
	beq.s	.done
	sub.w	#32,d0
	lsl.w	#3,d0
	lea	font,a2
	add.w	d0,a2
	move.l	a1,a3
	moveq	#8-1,d1
.row	move.b	(a2),(a3)			plane 1
	move.b	(a2)+,ROW(a3)			plane 2
	lea	LINE(a3),a3
	dbra	d1,.row
	addq.l	#1,a1
	bra.s	print
.done	rts

copper	dc.w	DIWSTRT,$2c81,DIWSTOP,$2cc1,DDFSTRT,$0038,DDFSTOP,$00d0
	dc.w	BPLCON0,$3200			3 planes
	dc.w	BPLCON1,0,BPLCON2,0
	dc.w	BPL1MOD,LINE-ROW		80: skip the other planes' lines
	dc.w	BPL2MOD,LINE-ROW
	dc.w	COLOR00,$102,COLOR01,$943,COLOR02,$421,COLOR03,$fc8	bricks, title
	dc.w	COLOR04,$025,COLOR05,$05a,COLOR06,$39e,COLOR07,$eff	the ball
planeptrs
	dc.w	BPL1PTH,0,BPL1PTL,0
	dc.w	BPL2PTH,0,BPL2PTL,0
	dc.w	BPL3PTH,0,BPL3PTL,0
	dc.w	$ffff,$fffe

* x, y, dx, dy, offset
bobs	dc.w	40,60,2,1
	dc.l	0
	dc.w	150,120,-1,2
	dc.l	0
	dc.w	240,40,3,-2
	dc.l	0

title	dc.b	'BLITTER: CLEAR, COPY, COOKIE-CUT',0
	even

* the ball: 32 lines of 3 planes, each 3 words (the third always 0, for the shift)
ball	dc.w	$0000,$2000,$0000,$0007,$c000,$0000,$0007,$e000,$0000
	dc.w	$0000,$0c00,$0000,$003f,$f000,$0000,$003f,$fc00,$0000
	dc.w	$0018,$0700,$0000,$00ff,$f800,$0000,$00ff,$ff00,$0000
	dc.w	$00fe,$0380,$0000,$03ff,$fc00,$0000,$03ff,$ffc0,$0000
	dc.w	$03fe,$01c0,$0000,$07ff,$fe00,$0000,$07ff,$ffe0,$0000
	dc.w	$07ff,$01e0,$0000,$0fff,$fe00,$0000,$0fff,$fff0,$0000
	dc.w	$07ff,$01e0,$0000,$1fff,$fe00,$0000,$1fff,$fff8,$0000
	dc.w	$0fff,$01f0,$0000,$1fff,$fe00,$0000,$1fff,$fff8,$0000
	dc.w	$0ffe,$01f0,$0000,$3fff,$fe00,$0000,$3fff,$fffc,$0000
	dc.w	$1ffe,$01f0,$0000,$3fff,$fe00,$0000,$3fff,$fffc,$0000
	dc.w	$1ffc,$03f0,$0000,$7fff,$fc00,$0000,$7fff,$fffe,$0000
	dc.w	$0ff8,$03f0,$0000,$7fff,$fc00,$0000,$7fff,$fffe,$0000
	dc.w	$0ff0,$03e0,$0000,$7fff,$fc00,$0000,$7fff,$fffe,$0000
	dc.w	$03c0,$07e0,$0000,$ffff,$f800,$0000,$ffff,$ffff,$0000
	dc.w	$0000,$0fe0,$0000,$ffff,$f000,$0000,$ffff,$ffff,$0000
	dc.w	$8000,$0fc0,$0000,$7fff,$f000,$0000,$ffff,$ffff,$0000
	dc.w	$8000,$1fc0,$0000,$7fff,$e000,$0000,$ffff,$ffff,$0000
	dc.w	$8000,$3f80,$0000,$7fff,$c000,$0000,$ffff,$ffff,$0000
	dc.w	$c000,$ff80,$0000,$3fff,$0000,$0000,$ffff,$ffff,$0000
	dc.w	$6001,$ff00,$0000,$1ffe,$0000,$0000,$7fff,$fffe,$0000
	dc.w	$700f,$fe00,$0000,$0ff0,$0000,$0000,$7fff,$fffe,$0000
	dc.w	$7fff,$fc00,$0000,$0000,$0000,$0000,$7fff,$fffe,$0000
	dc.w	$3fff,$f800,$0000,$0000,$0000,$0000,$3fff,$fffc,$0000
	dc.w	$3fff,$e000,$0000,$0000,$0000,$0000,$3fff,$fffc,$0000
	dc.w	$1fff,$8000,$0000,$0000,$0000,$0000,$1fff,$fff8,$0000
	dc.w	$07fe,$0000,$0000,$0000,$0000,$0000,$1fff,$fff8,$0000
	dc.w	$00e0,$0000,$0000,$0000,$0000,$0000,$0fff,$fff0,$0000
	dc.w	$0000,$0000,$0000,$0000,$0000,$0000,$07ff,$ffe0,$0000
	dc.w	$0000,$0000,$0000,$0000,$0000,$0000,$03ff,$ffc0,$0000
	dc.w	$0000,$0000,$0000,$0000,$0000,$0000,$00ff,$ff00,$0000
	dc.w	$0000,$0000,$0000,$0000,$0000,$0000,$003f,$fc00,$0000
	dc.w	$0000,$0000,$0000,$0000,$0000,$0000,$0007,$e000,$0000
* the brick tile: 16 lines of 3 planes, each 2 words
tile	dc.w	$0000,$0000,$ffff,$ffff,$0000,$0000
	dc.w	$7fff,$ffff,$ffff,$ffff,$0000,$0000
	dc.w	$7fff,$ffff,$8000,$0000,$0000,$0000
	dc.w	$7fff,$ffff,$8000,$0000,$0000,$0000
	dc.w	$7fff,$ffff,$8000,$0000,$0000,$0000
	dc.w	$7fff,$ffff,$8000,$0000,$0000,$0000
	dc.w	$7fff,$ffff,$8000,$0000,$0000,$0000
	dc.w	$7fff,$ffff,$8000,$0000,$0000,$0000
	dc.w	$0000,$0000,$ffff,$ffff,$0000,$0000
	dc.w	$ffff,$7fff,$ffff,$ffff,$0000,$0000
	dc.w	$ffff,$7fff,$0000,$8000,$0000,$0000
	dc.w	$ffff,$7fff,$0000,$8000,$0000,$0000
	dc.w	$ffff,$7fff,$0000,$8000,$0000,$0000
	dc.w	$ffff,$7fff,$0000,$8000,$0000,$0000
	dc.w	$ffff,$7fff,$0000,$8000,$0000,$0000
	dc.w	$ffff,$7fff,$0000,$8000,$0000,$0000
* 8x8 font: the characters from ' ' to 'Z' (ASCII 32-90), 8 bytes each, top row first,
* bit 7 is the leftmost pixel
font	dc.b	$00,$00,$00,$00,$00,$00,$00,$00		space
	dc.b	$30,$78,$78,$30,$30,$00,$30,$00
	dc.b	$6c,$6c,$6c,$00,$00,$00,$00,$00
	dc.b	$6c,$6c,$fe,$6c,$fe,$6c,$6c,$00
	dc.b	$30,$7c,$c0,$78,$0c,$f8,$30,$00
	dc.b	$00,$c6,$cc,$18,$30,$66,$c6,$00
	dc.b	$38,$6c,$38,$76,$dc,$cc,$76,$00
	dc.b	$30,$30,$60,$00,$00,$00,$00,$00
	dc.b	$18,$30,$60,$60,$60,$30,$18,$00
	dc.b	$60,$30,$18,$18,$18,$30,$60,$00
	dc.b	$00,$66,$3c,$ff,$3c,$66,$00,$00
	dc.b	$00,$30,$30,$fc,$30,$30,$00,$00
	dc.b	$00,$00,$00,$00,$00,$30,$30,$60
	dc.b	$00,$00,$00,$fc,$00,$00,$00,$00
	dc.b	$00,$00,$00,$00,$00,$30,$30,$00
	dc.b	$06,$0c,$18,$30,$60,$c0,$80,$00
	dc.b	$7c,$c6,$ce,$de,$f6,$e6,$7c,$00		0
	dc.b	$30,$70,$30,$30,$30,$30,$fc,$00		1
	dc.b	$78,$cc,$0c,$38,$60,$cc,$fc,$00		2
	dc.b	$78,$cc,$0c,$38,$0c,$cc,$78,$00		3
	dc.b	$1c,$3c,$6c,$cc,$fe,$0c,$1e,$00		4
	dc.b	$fc,$c0,$f8,$0c,$0c,$cc,$78,$00		5
	dc.b	$38,$60,$c0,$f8,$cc,$cc,$78,$00		6
	dc.b	$fc,$cc,$0c,$18,$30,$30,$30,$00		7
	dc.b	$78,$cc,$cc,$78,$cc,$cc,$78,$00		8
	dc.b	$78,$cc,$cc,$7c,$0c,$18,$70,$00		9
	dc.b	$00,$30,$30,$00,$00,$30,$30,$00
	dc.b	$00,$30,$30,$00,$00,$30,$30,$60
	dc.b	$18,$30,$60,$c0,$60,$30,$18,$00
	dc.b	$00,$00,$fc,$00,$00,$fc,$00,$00
	dc.b	$60,$30,$18,$0c,$18,$30,$60,$00
	dc.b	$78,$cc,$0c,$18,$30,$00,$30,$00
	dc.b	$7c,$c6,$de,$de,$de,$c0,$78,$00
	dc.b	$30,$78,$cc,$cc,$fc,$cc,$cc,$00		A
	dc.b	$fc,$66,$66,$7c,$66,$66,$fc,$00		B
	dc.b	$3c,$66,$c0,$c0,$c0,$66,$3c,$00		C
	dc.b	$f8,$6c,$66,$66,$66,$6c,$f8,$00		D
	dc.b	$fe,$62,$68,$78,$68,$62,$fe,$00		E
	dc.b	$fe,$62,$68,$78,$68,$60,$f0,$00		F
	dc.b	$3c,$66,$c0,$c0,$ce,$66,$3e,$00		G
	dc.b	$cc,$cc,$cc,$fc,$cc,$cc,$cc,$00		H
	dc.b	$78,$30,$30,$30,$30,$30,$78,$00		I
	dc.b	$1e,$0c,$0c,$0c,$cc,$cc,$78,$00		J
	dc.b	$e6,$66,$6c,$78,$6c,$66,$e6,$00		K
	dc.b	$f0,$60,$60,$60,$62,$66,$fe,$00		L
	dc.b	$c6,$ee,$fe,$fe,$d6,$c6,$c6,$00		M
	dc.b	$c6,$e6,$f6,$de,$ce,$c6,$c6,$00		N
	dc.b	$38,$6c,$c6,$c6,$c6,$6c,$38,$00		O
	dc.b	$fc,$66,$66,$7c,$60,$60,$f0,$00		P
	dc.b	$78,$cc,$cc,$cc,$dc,$78,$1c,$00		Q
	dc.b	$fc,$66,$66,$7c,$6c,$66,$e6,$00		R
	dc.b	$78,$cc,$e0,$70,$1c,$cc,$78,$00		S
	dc.b	$fc,$b4,$30,$30,$30,$30,$78,$00		T
	dc.b	$cc,$cc,$cc,$cc,$cc,$cc,$fc,$00		U
	dc.b	$cc,$cc,$cc,$cc,$cc,$78,$30,$00		V
	dc.b	$c6,$c6,$c6,$d6,$fe,$ee,$c6,$00		W
	dc.b	$c6,$c6,$6c,$38,$38,$6c,$c6,$00		X
	dc.b	$cc,$cc,$cc,$78,$30,$30,$78,$00		Y
	dc.b	$fe,$c6,$8c,$18,$32,$66,$fe,$00		Z

	section	buffers,bss_c		the blitter reaches only chip RAM
screen	ds.b	LINE*HEIGHT
	ds.b	8			the last bob's spare word may run past
bg	ds.b	LINE*HEIGHT
	ds.b	8
mask	ds.w	BOB_W*BOB_H*PLANES
