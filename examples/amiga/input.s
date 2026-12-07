* Input: a joystick in port 2 and a mouse in port 1, each moving a sprite.
* Boxes light up for the joystick's four directions and fire button and for the mouse
* buttons; the smiley turns red while fire is held. Reads JOY1DAT (joystick), JOY0DAT
* (mouse counters), CIA-A port A (fire and left mouse buttons) and POTGOR (right button).
*
*	necro -t amiga -o input.exe examples/amiga/input.s
*
* The Amiga's two ports take a mouse or a joystick; Denise counts the mouse's movement
* in JOYnDAT, and the same registers give a joystick's switches:
*
*	JOYnDAT	bits 15-8 vertical count, 7-0 horizontal count (mouse)
*		joystick: right = bit 1, left = bit 9,
*		down = bit 1 EOR bit 0, up = bit 9 EOR bit 8
*	CIA-A PRA ($BFE001)  bit 7: fire of port 2, bit 6: fire of port 1 = left mouse
*		button, 0 when pressed
*	POTGOR	bit 10: port 1 pin 9 = right mouse button, 0 when pressed (POTGO
*		must make that pin an input pulled high first)
*
* A mouse counter is 8 bits and wraps: the movement since the last frame is the
* difference of two readings as a signed byte (a mouse cannot move 128 counts in a frame).

ROW		equ	40
HEIGHT		equ	256
BOX_W		equ	7			bytes: 56 pixels
BOX_H		equ	16
ARROW_H		equ	14
SMILE_H		equ	16
* the bits of d5, the state of the inputs (1: pressed)
B_UP		equ	0
B_DOWN		equ	1
B_LEFT		equ	2
B_RIGHT		equ	3
B_FIRE		equ	4
B_LMB		equ	5
B_RMB		equ	6
NBUTTONS	equ	7

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	move.w	#$ff00,POTGO(a6)		the pot pins as inputs, pulled high

	lea	planeptrs,a0			two planes
	move.l	#planes,d0
	bsr	setptr
	add.l	#ROW*HEIGHT,d0
	bsr	setptr
	lea	sprptrs,a0			sprite 0: the mouse pointer
	move.l	#arrow,d0
	bsr	setptr
	move.l	#empty,d0
	bsr	setptr
	move.l	#smile,d0			sprite 2: the joystick's smiley
	bsr	setptr
	moveq	#5-1,d1				the others: nothing
.empty	move.l	#empty,d0
	bsr	setptr
	dbra	d1,.empty

	lea	titles,a4			the titles
.title	move.w	(a4)+,d0
	bmi.s	.boxes
	move.l	(a4)+,a0
	lea	planes,a1
	add.w	d0,a1
	bsr	print
	bra.s	.title
.boxes	lea	buttons,a4			each box: an outline and its name, in
	moveq	#NBUTTONS-1,d7			plane 1 (colour 1)
.box	bsr	boxaddr
	lea	(BOX_H-1)*ROW(a1),a2
	moveq	#BOX_W-1,d0
.hline	st	(a1,d0.w)			top and bottom lines
	st	(a2,d0.w)
	dbra	d0,.hline
	moveq	#BOX_H-1,d0
	move.l	a1,a2
.vline	or.b	#$80,(a2)			left and right edges
	or.b	#$01,BOX_W-1(a2)
	lea	ROW(a2),a2
	dbra	d0,.vline
	add.w	4(a4),a1			the name, 4 lines down
	lea	4*ROW(a1),a1
	move.l	6(a4),a0
	bsr	print
	lea	10(a4),a4
	dbra	d7,.box

	move.w	#244,joy_x			the starting positions
	move.w	#100,joy_y
	move.w	#160,mouse_x
	move.w	#196,mouse_y
	move.w	JOY0DAT(a6),last_mouse

	bsr	wait_frame
	bsr	update
	move.l	#copper,COP1LC(a6)
	move.w	d0,COPJMP1(a6)
	move.w	#$83a0,DMACON(a6)		SET | DMAEN | BPLEN | COPEN | SPREN
loop	bsr	wait_frame
	bsr	update
	bra.s	loop

* Reads the inputs, moves the sprites and lights the boxes.
update	moveq	#0,d5				d5 = the buttons held

	move.w	JOY1DAT(a6),d0			the joystick in port 2
	btst	#1,d0
	beq.s	.notr
	bset	#B_RIGHT,d5
.notr	btst	#9,d0
	beq.s	.notl
	bset	#B_LEFT,d5
.notl	move.w	d0,d1				bit 0 = bit 1 EOR bit 0 (down),
	lsr.w	#1,d1				bit 8 = bit 9 EOR bit 8 (up)
	eor.w	d0,d1
	btst	#0,d1
	beq.s	.notd
	bset	#B_DOWN,d5
.notd	btst	#8,d1
	beq.s	.notu
	bset	#B_UP,d5
.notu	btst	#7,CIAAPRA			btst on memory tests a byte: bit 7 of
	bne.s	.nofire				$BFE001, the port 2 fire button
	bset	#B_FIRE,d5
.nofire	btst	#6,CIAAPRA			bit 6: port 1 fire, the left mouse button
	bne.s	.nolmb
	bset	#B_LMB,d5
.nolmb	btst	#10-8,POTGOR(a6)		bit 10 of the word is bit 2 of its first
	bne.s	.normb				(high) byte: the right mouse button
	bset	#B_RMB,d5
.normb

	move.w	joy_x,d0			the smiley: 2 pixels a frame
	btst	#B_LEFT,d5
	beq.s	.jl
	subq.w	#2,d0
.jl	btst	#B_RIGHT,d5
	beq.s	.jr
	addq.w	#2,d0
.jr	move.w	#320-16,d1
	bsr	clamp
	move.w	d0,joy_x
	move.w	joy_y,d0
	btst	#B_UP,d5
	beq.s	.ju
	subq.w	#2,d0
.ju	btst	#B_DOWN,d5
	beq.s	.jd
	addq.w	#2,d0
.jd	move.w	#HEIGHT-SMILE_H,d1
	bsr	clamp
	move.w	d0,joy_y
	move.w	#$fd2,d0			yellow, or red while fire is held
	btst	#B_FIRE,d5
	beq.s	.colour
	move.w	#$f33,d0
.colour	move.w	d0,smilecol+2			in the copper list
	lea	smile,a0
	move.w	joy_x,d0
	move.w	joy_y,d1
	moveq	#SMILE_H,d2
	bsr	setspr

	move.w	JOY0DAT(a6),d0			the mouse: how far each counter moved
	move.w	last_mouse,d1
	move.w	d0,last_mouse
	move.b	d0,d2
	sub.b	d1,d2				horizontal, -128..127
	ext.w	d2
	lsr.w	#8,d0
	lsr.w	#8,d1
	sub.b	d1,d0				vertical
	ext.w	d0
	add.w	mouse_y,d0
	move.w	#HEIGHT-1,d1
	bsr	clamp
	move.w	d0,mouse_y
	move.w	mouse_x,d0
	add.w	d2,d0
	move.w	#320-1,d1
	bsr	clamp
	move.w	d0,mouse_x
	lea	arrow,a0
	move.w	mouse_y,d1
	moveq	#ARROW_H,d2
	bsr	setspr

	lea	buttons,a4			light the boxes: fill them in plane 2,
	moveq	#0,d7				so the box is colour 2 and its name 3
.light	bsr.s	boxaddr
	add.l	#ROW*HEIGHT,a1
	moveq	#0,d0
	btst	d7,d5
	beq.s	.off
	moveq	#-1,d0
.off	moveq	#BOX_H-1,d1
.fline	moveq	#BOX_W-1,d2
	move.l	a1,a2
.fbyte	move.b	d0,(a2)+
	dbra	d2,.fbyte
	lea	ROW(a1),a1
	dbra	d1,.fline
	lea	10(a4),a4
	addq.w	#1,d7
	cmp.w	#NBUTTONS,d7
	bne.s	.light
	rts

* a1 = the top left byte of the box at a4, in plane 1
boxaddr	move.w	2(a4),d0
	mulu	#ROW,d0
	add.w	(a4),d0
	lea	planes,a1
	add.w	d0,a1
	rts

* d0 limited to 0..d1
clamp	tst.w	d0
	bpl.s	.pos
	moveq	#0,d0
.pos	cmp.w	d1,d0
	ble.s	.ok
	move.w	d1,d0
.ok	rts

* Writes the POS and CTL words of the sprite list at a0, for the sprite at x = d0,
* y = d1 in the display, d2 lines high.
setspr	add.w	#128,d0				HSTART
	add.w	#$2c,d1				VSTART
	add.w	d1,d2				VSTOP
	move.w	d1,d3				POS: VSTART bits 7-0, HSTART bits 8-1
	lsl.w	#8,d3
	move.w	d0,d4
	lsr.w	#1,d4
	move.b	d4,d3
	move.w	d3,(a0)
	move.w	d2,d3				CTL: VSTOP bits 7-0, VSTART bit 8 (bit 2),
	lsl.w	#8,d3				VSTOP bit 8 (bit 1), HSTART bit 0 (bit 0)
	btst	#8,d1
	beq.s	.v8
	bset	#2,d3
.v8	btst	#8,d2
	beq.s	.e8
	bset	#1,d3
.e8	btst	#0,d0
	beq.s	.h0
	bset	#0,d3
.h0	move.w	d3,2(a0)
	rts

* Writes the address d0 into the copper list's MOVE pair at a0 (high word, low word).
setptr	swap	d0
	move.w	d0,2(a0)
	swap	d0
	move.w	d0,6(a0)
	addq.l	#8,a0
	rts

wait_frame
.leave	move.l	VPOSR(a6),d0			leave line 303, then wait for it
	and.l	#$1ff00,d0
	cmp.l	#303<<8,d0
	beq.s	.leave
.wait	move.l	VPOSR(a6),d0
	and.l	#$1ff00,d0
	cmp.l	#303<<8,d0
	bne.s	.wait
	rts

* Prints the zero-terminated text at a0 into plane 1 from address a1.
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
	dc.w	BPLCON0,$2200,BPLCON1,0,BPL1MOD,0,BPL2MOD,0
	dc.w	BPLCON2,$0024			sprites in front of the planes
	dc.w	COLOR00,$123,COLOR01,$89a	background, names and outlines
	dc.w	COLOR02,$e60,COLOR03,$fff	a lit box, its name
	dc.w	COLOR17,$e33,COLOR18,$fff	the pointer: red, white outline
smilecol
	dc.w	COLOR21,$fd2,COLOR22,$420,COLOR23,$fff	the smiley
planeptrs
	dc.w	BPL1PTH,0,BPL1PTL,0
	dc.w	BPL2PTH,0,BPL2PTL,0
sprptrs	dc.w	SPR0PTH,0,SPR0PTL,0
	dc.w	SPR1PTH,0,SPR1PTL,0
	dc.w	SPR2PTH,0,SPR2PTL,0
	dc.w	SPR3PTH,0,SPR3PTL,0
	dc.w	SPR4PTH,0,SPR4PTL,0
	dc.w	SPR5PTH,0,SPR5PTL,0
	dc.w	SPR6PTH,0,SPR6PTL,0
	dc.w	SPR7PTH,0,SPR7PTL,0
	dc.w	$ffff,$fffe

* The sprite lists: POS and CTL (written by setspr), the image, the end.
arrow	dc.w	0,0
	dc.w	$0000,$c000		LL..............
	dc.w	$4000,$a000		L#L.............
	dc.w	$6000,$9000		L##L............
	dc.w	$7000,$8800		L###L...........
	dc.w	$7800,$8400		L####L..........
	dc.w	$7c00,$8200		L#####L.........
	dc.w	$7e00,$8100		L######L........
	dc.w	$7f00,$8080		L#######L.......
	dc.w	$7800,$8780		L####LLLL.......
	dc.w	$6c00,$9200		L##L##L.........
	dc.w	$4600,$a900		L#L.L##L........
	dc.w	$0300,$c480		LL...L##L.......
	dc.w	$0180,$0240		......L##L......
	dc.w	$0000,$0180		.......LL.......
	dc.w	0,0

smile	dc.w	0,0
	dc.w	$0000,$07e0		.....######.....
	dc.w	$07e0,$1818		...##oooooo##...
	dc.w	$1ff8,$2004		..#oooooooooo#..
	dc.w	$3ffc,$4602		.#oooLLooooooo#.
	dc.w	$3f24,$4cda		.#ooLLoo##o##o#.
	dc.w	$7f26,$80d9		#ooooooo##o##oo#
	dc.w	$7ffe,$8001		#oooooooooooooo#
	dc.w	$7ffe,$8001		#oooooooooooooo#
	dc.w	$6ff6,$9009		#oo#oooooooo#oo#
	dc.w	$77ee,$8811		#ooo#oooooo#ooo#
	dc.w	$781e,$87e1		#oooo######oooo#
	dc.w	$3ffc,$4002		.#oooooooooooo#.
	dc.w	$3ffc,$4002		.#oooooooooooo#.
	dc.w	$1ff8,$2004		..#oooooooooo#..
	dc.w	$07e0,$1818		...##oooooo##...
	dc.w	$0000,$07e0		.....######.....
	dc.w	0,0

* offset of the text (line * 40 + byte), the text
titles	dc.w	16*ROW+11
	dc.l	t_joy
	dc.w	136*ROW+12
	dc.l	t_mouse
	dc.w	232*ROW+3
	dc.l	t_regs
	dc.w	-1
* box x (bytes), box y, name x in the box (bytes), name, in the order of the bits of d5
buttons	dc.w	9,44,2
	dc.l	t_up
	dc.w	9,92,1
	dc.l	t_down
	dc.w	2,68,1
	dc.l	t_left
	dc.w	16,68,1
	dc.l	t_right
	dc.w	28,68,1
	dc.l	t_fire
	dc.w	9,160,1
	dc.l	t_left
	dc.w	22,160,1
	dc.l	t_right

t_joy	dc.b	'JOYSTICK IN PORT 2',0
t_mouse	dc.b	'MOUSE IN PORT 1',0
t_regs	dc.b	'JOY1DAT JOY0DAT CIA-A PRA POTGOR',0
t_up	dc.b	'UP',0
t_down	dc.b	'DOWN',0
t_left	dc.b	'LEFT',0
t_right	dc.b	'RIGHT',0
t_fire	dc.b	'FIRE',0
	even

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
planes	ds.b	ROW*HEIGHT*2
empty	ds.l	1			an empty sprite list
joy_x	ds.w	1
joy_y	ds.w	1
mouse_x	ds.w	1
mouse_y	ds.w	1
last_mouse
	ds.w	1			JOY0DAT last frame
