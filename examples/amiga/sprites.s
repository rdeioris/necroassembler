* Sprites: four ghosts walking along corridors, animated over four frames.
* Hardware sprites 0, 2, 4 and 6 over a one-bitplane background: each is 16 pixels wide,
* 3 colours plus transparent, read by sprite DMA from a list in chip RAM that holds its
* position words and image. Every frame the CPU picks an animation frame (feet and the
* direction of the eyes), copies it into the list and writes the new position.
*
*	necro -t amiga -o sprites.exe examples/amiga/sprites.s
*
* A sprite's list in chip RAM:
*	POS	bits 15-8 VSTART (first line, bits 7-0), bits 7-0 HSTART bits 8-1
*	CTL	bits 15-8 VSTOP (line after the last, bits 7-0), bit 2 VSTART bit 8,
*		bit 1 VSTOP bit 8, bit 0 HSTART bit 0
*	then two words per line: plane A (bit 0 of the colour) and plane B (bit 1)
*	and two zero words to end it (or the POS/CTL of the sprite's next use lower down).
* Positions are in beam coordinates: the display window starts on line $2c, and a
* sprite at HSTART 128 + x shows at pixel x. Sprites 0/1 take colours 17-19, 2/3 21-23,
* 4/5 25-27 and 6/7 29-31; sprite colour 0 is transparent.

NGHOSTS		equ	4
LINES		equ	16			lines of a ghost
SPRBUF		equ	4+LINES*4+4		POS, CTL, the image and the end words
ROW		equ	40
HEIGHT		equ	256
MAXX		equ	320-16

	rsreset					one ghost
g_x		rs.w	1			0..MAXX
g_dx		rs.w	1			pixels a frame, + right, - left
g_y		rs.w	1			top line in the display
g_size		rs.w	0

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)		no interrupts, no DMA while we set up
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)

	lea	plane,a0			the background
	move.l	a0,d0
	lea	planeptr,a1
	move.w	d0,6(a1)
	swap	d0
	move.w	d0,2(a1)
	lea	16*ROW+12(a0),a1		the title, centred
	lea	title,a0
	bsr	print
	lea	240*ROW+2+plane,a1
	lea	footer,a0
	bsr	print
	lea	lanes,a2			the corridors' walls
	moveq	#NGHOSTS,d2			one more wall than ghosts
.wall	move.w	(a2)+,d0
	mulu	#ROW,d0
	lea	plane,a0
	add.l	d0,a0
	moveq	#ROW*2-1,d0			two lines thick
.wline	st	(a0)+
	dbra	d0,.wline
	dbra	d2,.wall

* The eight sprite pointers in the copper list: the even sprites show a ghost each, the
* odd ones point at an empty list (two zero words), or they would show garbage.
	lea	sprptrs,a0
	move.l	#sprites,d0
	moveq	#8-1,d1
.ptr	move.l	#empty,d2
	btst	#0,d1				d1 counts down: 7 (sprite 0) .. 0 (sprite 7)
	beq.s	.store
	move.l	d0,d2
	add.l	#SPRBUF,d0
.store	swap	d2
	move.w	d2,2(a0)
	swap	d2
	move.w	d2,6(a0)
	addq.l	#8,a0
	dbra	d1,.ptr

	moveq	#0,d7				d7 = frame counter
	bsr	update				fill the lists before sprite DMA starts
	move.l	#copper,COP1LC(a6)
	move.w	d0,COPJMP1(a6)
	move.w	#$83a0,DMACON(a6)		SET | DMAEN | BPLEN | COPEN | SPREN

loop	bsr	wait_frame			below the display: the sprites are not
	addq.w	#1,d7			being read, so their lists can change
	bsr	update
	bra.s	loop

* Moves the ghosts and rewrites their sprite lists.
update	lea	ghosts,a2
	lea	sprites,a3
	moveq	#NGHOSTS-1,d6
.ghost	move.w	g_x(a2),d0			walk, turning round at the edges
	add.w	g_dx(a2),d0
	bmi.s	.turn
	cmp.w	#MAXX,d0
	ble.s	.walk
.turn	neg.w	g_dx(a2)
	move.w	g_x(a2),d0
.walk	move.w	d0,g_x(a2)

	moveq	#0,d1				the frame: 0-1 looking left, 2-3 right
	tst.w	g_dx(a2)
	bmi.s	.left
	moveq	#2,d1
.left	move.w	d7,d2				the feet change every 8 frames
	lsr.w	#3,d2
	and.w	#1,d2
	add.w	d2,d1
	lsl.w	#6,d1				64 bytes a frame
	lea	frames,a0
	add.w	d1,a0

	add.w	#128,d0				d0 = HSTART
	move.w	g_y(a2),d2
	add.w	#$2c,d2				d2 = VSTART
	move.w	d2,d3
	add.w	#LINES,d3			d3 = VSTOP
	move.w	d2,d4				POS: VSTART bits 7-0, HSTART bits 8-1
	lsl.w	#8,d4
	move.w	d0,d5
	lsr.w	#1,d5
	move.b	d5,d4
	move.w	d4,(a3)
	move.w	d3,d4				CTL: VSTOP bits 7-0 and the extra bits
	lsl.w	#8,d4
	btst	#8,d2
	beq.s	.v8
	bset	#2,d4				VSTART bit 8: lines 256 and below
.v8	btst	#8,d3
	beq.s	.e8
	bset	#1,d4				VSTOP bit 8
.e8	btst	#0,d0
	beq.s	.h0
	bset	#0,d4				HSTART bit 0
.h0	move.w	d4,2(a3)
	lea	4(a3),a1			the image, then the end of the list
	moveq	#LINES-1,d4
.copy	move.l	(a0)+,(a1)+
	dbra	d4,.copy
	clr.l	(a1)
	lea	g_size(a2),a2
	lea	SPRBUF(a3),a3
	dbra	d6,.ghost
	rts

* Waits for line 303, below the display (the beam position is in VPOSR/VHPOSR: bits
* 16-8 of the long are the line). Leaves line 303 first, in case it is still there.
wait_frame
.leave	move.l	VPOSR(a6),d0
	and.l	#$1ff00,d0
	cmp.l	#303<<8,d0
	beq.s	.leave
.wait	move.l	VPOSR(a6),d0
	and.l	#$1ff00,d0
	cmp.l	#303<<8,d0
	bne.s	.wait
	rts

* Prints the zero-terminated text at a0 into the plane from address a1.
print	moveq	#0,d0
	move.b	(a0)+,d0
	beq.s	.done
	sub.w	#32,d0
	lsl.w	#3,d0
	lea	font,a2
	add.w	d0,a2
	move.l	a1,a3
	moveq	#8-1,d1
.row	move.b	(a2)+,(a3)
	lea	ROW(a3),a3
	dbra	d1,.row
	addq.l	#1,a1
	bra.s	print
.done	rts

copper	dc.w	DIWSTRT,$2c81,DIWSTOP,$2cc1,DDFSTRT,$0038,DDFSTOP,$00d0
	dc.w	BPLCON0,$1200			one bitplane
	dc.w	BPLCON1,0,BPL1MOD,0
	dc.w	BPLCON2,$0024			the playfield behind every sprite
	dc.w	COLOR00,$001,COLOR01,$33c	black, blue walls
	dc.w	COLOR17,$f00,COLOR18,$fff,COLOR19,$22e	sprite 0: body, eye, pupil
	dc.w	COLOR21,$fbe,COLOR22,$fff,COLOR23,$22e	sprite 2
	dc.w	COLOR25,$0ef,COLOR26,$fff,COLOR27,$22e	sprite 4
	dc.w	COLOR29,$fb5,COLOR30,$fff,COLOR31,$22e	sprite 6
planeptr
	dc.w	BPL1PTH,0,BPL1PTL,0
sprptrs	dc.w	SPR0PTH,0,SPR0PTL,0		like the planes, the sprite pointers
	dc.w	SPR1PTH,0,SPR1PTL,0		are moved along by the DMA and must be
	dc.w	SPR2PTH,0,SPR2PTL,0		set again every frame
	dc.w	SPR3PTH,0,SPR3PTL,0
	dc.w	SPR4PTH,0,SPR4PTL,0
	dc.w	SPR5PTH,0,SPR5PTL,0
	dc.w	SPR6PTH,0,SPR6PTL,0
	dc.w	SPR7PTH,0,SPR7PTL,0
	dc.w	$ffff,$fffe

* x, pixels a frame, top line
ghosts	dc.w	40,2,70
	dc.w	200,-1,118
	dc.w	100,1,166
	dc.w	260,-2,210
* the walls between the corridors
lanes	dc.w	54,102,150,198,246-12

title	dc.b	'HARDWARE SPRITES',0
footer	dc.b	'16 PIXELS WIDE, 3 COLOURS, ANY HEIGHT',0
	even

* The four frames, 16 lines of two words: plane A, plane B.
* . transparent, # body (colour 1), o eye (colour 2), L pupil (colour 3)
* frame 0: looking left, skirt 1
frames	dc.w	$03c0,$0000		......####......
	dc.w	$0ff0,$0000		....########....
	dc.w	$1ff8,$0000		...##########...
	dc.w	$33cc,$0c30		..##oo####oo##..
	dc.w	$6186,$1e78		.##oooo##oooo##.
	dc.w	$79e6,$1e78		.##LLoo##LLoo##.
	dc.w	$79e6,$1e78		.##LLoo##LLoo##.
	dc.w	$73ce,$0c30		.###oo####oo###.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$6e76,$0000		.##.###..###.##.
	dc.w	$4662,$0000		.#...##..##...#.
* frame 1: looking left, skirt 2
	dc.w	$03c0,$0000		......####......
	dc.w	$0ff0,$0000		....########....
	dc.w	$1ff8,$0000		...##########...
	dc.w	$33cc,$0c30		..##oo####oo##..
	dc.w	$6186,$1e78		.##oooo##oooo##.
	dc.w	$79e6,$1e78		.##LLoo##LLoo##.
	dc.w	$79e6,$1e78		.##LLoo##LLoo##.
	dc.w	$73ce,$0c30		.###oo####oo###.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7bde,$0000		.####.####.####.
	dc.w	$318c,$0000		..##...##...##..
* frame 2: looking right, skirt 1
	dc.w	$03c0,$0000		......####......
	dc.w	$0ff0,$0000		....########....
	dc.w	$1ff8,$0000		...##########...
	dc.w	$33cc,$0c30		..##oo####oo##..
	dc.w	$6186,$1e78		.##oooo##oooo##.
	dc.w	$679e,$1e78		.##ooLL##ooLL##.
	dc.w	$679e,$1e78		.##ooLL##ooLL##.
	dc.w	$73ce,$0c30		.###oo####oo###.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$6e76,$0000		.##.###..###.##.
	dc.w	$4662,$0000		.#...##..##...#.
* frame 3: looking right, skirt 2
	dc.w	$03c0,$0000		......####......
	dc.w	$0ff0,$0000		....########....
	dc.w	$1ff8,$0000		...##########...
	dc.w	$33cc,$0c30		..##oo####oo##..
	dc.w	$6186,$1e78		.##oooo##oooo##.
	dc.w	$679e,$1e78		.##ooLL##ooLL##.
	dc.w	$679e,$1e78		.##ooLL##ooLL##.
	dc.w	$73ce,$0c30		.###oo####oo###.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7ffe,$0000		.##############.
	dc.w	$7bde,$0000		.####.####.####.
	dc.w	$318c,$0000		..##...##...##..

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

	section	buffers,bss_c
plane	ds.b	ROW*HEIGHT
sprites	ds.b	SPRBUF*NGHOSTS		the ghosts' sprite lists
empty	ds.l	1			an empty sprite list: POS and CTL 0
