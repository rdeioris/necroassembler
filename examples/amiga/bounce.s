* Bounce: a 16x16 ball, one hardware sprite, bounces around a black screen.
* Sprite DMA reads the ball from a list in chip RAM: two control words that hold its
* position, then its picture. Every frame, below the display, the program writes the new
* position into those two words. Behind the ball is one empty bitplane: Denise only shows
* sprites where bitplanes are fetched.
*
*	necro -t amiga -o bounce.exe examples/amiga/bounce.s

SCREEN_W	equ	320
SCREEN_H	equ	256
ROW		equ	SCREEN_W/8		bytes in a line of the bitplane
BALL_SIZE	equ	16

	section	main,code_c		chip RAM: the copper and sprite DMA read from here

start	lea	CUSTOM,a6			a6: the custom chips, for the whole program
	move.w	#$7fff,INTENA(a6)		no interrupts
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)		no DMA while we set up

* The bitplane: cleared to 0, and its address in the copper list.
	lea	plane,a0
	move.l	a0,d0
	move.w	d0,planeptr+6			BPL1PTL: the low word
	swap	d0
	move.w	d0,planeptr+2			BPL1PTH: the high word
	moveq	#0,d0
	move.w	#ROW*SCREEN_H/4-1,d1
.clear	move.l	d0,(a0)+
	dbra	d1,.clear

* The eight sprite pointers in the copper list: sprite 0 shows the ball, the other seven
* an empty list, or they would show whatever their pointers happen to hold.
	lea	sprptrs,a0
	move.l	#ball,d0
	moveq	#8-1,d1
.ptr	swap	d0
	move.w	d0,2(a0)			SPRxPTH: the high word
	swap	d0
	move.w	d0,6(a0)			SPRxPTL: the low word
	move.l	#empty,d0			the next ones: nothing
	addq.l	#8,a0
	dbra	d1,.ptr

	move.w	#40,d6				d6, d7: the ball's x and y on screen
	move.w	#30,d7
	moveq	#2,d4				d4, d5: its step a frame
	moveq	#1,d5
	bsr	set_pos				a position before sprite DMA reads it

	move.l	#copper,COP1LC(a6)		the copper list, run from the top every frame
	move.w	d0,COPJMP1(a6)			start it now
	move.w	#$83a0,DMACON(a6)		SET | DMAEN | BPLEN | COPEN | SPREN

*---------------------------------------------------------------------------------------------
* Every frame: wait until the beam is below the display, move the ball, write its position.
*---------------------------------------------------------------------------------------------
main	bsr	wait_frame
	bsr	move_ball
	bsr	set_pos
	bra.s	main

* wait_frame: return when the beam reaches line 303, below the display. VPOSR and VHPOSR
* read as one long hold the line in bits 16-8. Leave line 303 first, in case it is still there.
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

* move_ball: add the steps; at an edge, turn the step around and take it back.
move_ball
	add.w	d4,d6
	cmp.w	#SCREEN_W-BALL_SIZE,d6
	bls.s	.x_ok				0 <= x <= 304 (unsigned: below 0 is huge)
	neg.w	d4
	add.w	d4,d6
.x_ok	add.w	d5,d7
	cmp.w	#SCREEN_H-BALL_SIZE,d7
	bls.s	.y_ok
	neg.w	d5
	add.w	d5,d7
.y_ok	rts

* set_pos: the sprite's two control words, from x (d6) and y (d7). Positions are in beam
* coordinates: the display window starts on line $2c, and pixel 0 is at HSTART 128.
*	POS	bits 15-8 VSTART bits 7-0, bits 7-0 HSTART bits 8-1
*	CTL	bits 15-8 VSTOP bits 7-0, bit 2 VSTART bit 8, bit 1 VSTOP bit 8, bit 0 HSTART bit 0
set_pos	move.w	d6,d2
	add.w	#128,d2				d2 = HSTART
	move.w	d7,d0
	add.w	#$2c,d0				d0 = VSTART, the first line
	move.w	d2,d1				POS: VSTART bits 7-0, then HSTART bits 8-1
	lsr.w	#1,d1
	move.w	d0,d3
	lsl.w	#8,d3
	move.b	d1,d3
	move.w	d3,ball
	move.w	d0,d1
	add.w	#BALL_SIZE,d1			d1 = VSTOP, the line after the last
	move.w	d1,d3				CTL: VSTOP bits 7-0, then the extra bits
	lsl.w	#8,d3
	btst	#8,d0
	beq.s	.v8
	bset	#2,d3				VSTART bit 8: the lines from 256 on
.v8	btst	#8,d1
	beq.s	.e8
	bset	#1,d3				VSTOP bit 8
.e8	btst	#0,d2
	beq.s	.h0
	bset	#0,d3				HSTART bit 0
.h0	move.w	d3,ball+2
	rts

*---------------------------------------------------------------------------------------------
* The copper list: the display window, the colours and the bitplane and sprite pointers,
* set again at the top of every frame (the DMA moves the pointers along as it reads).
copper	dc.w	DIWSTRT,$2c81,DIWSTOP,$2cc1	the display window: 320x256 from line $2c
	dc.w	DDFSTRT,$0038,DDFSTOP,$00d0
	dc.w	BPLCON0,$1200			one bitplane, all 0: colour 0 everywhere
	dc.w	BPLCON1,0,BPL1MOD,0
	dc.w	BPLCON2,$0024			sprites in front of the playfield
	dc.w	COLOR00,$000			black
	dc.w	COLOR17,$600			sprite 0's colour 1: dark red, the outline
	dc.w	COLOR18,$e20			colour 2: red
	dc.w	COLOR19,$fe8			colour 3: pale yellow, the shine
planeptr	dc.w	BPL1PTH,0,BPL1PTL,0
sprptrs	dc.w	SPR0PTH,0,SPR0PTL,0
	dc.w	SPR1PTH,0,SPR1PTL,0
	dc.w	SPR2PTH,0,SPR2PTL,0
	dc.w	SPR3PTH,0,SPR3PTL,0
	dc.w	SPR4PTH,0,SPR4PTL,0
	dc.w	SPR5PTH,0,SPR5PTL,0
	dc.w	SPR6PTH,0,SPR6PTL,0
	dc.w	SPR7PTH,0,SPR7PTL,0
	dc.w	$ffff,$fffe			wait for a line that never comes: the end

* The ball's sprite list: POS and CTL, then two words a line, plane A (bit 0 of the colour)
* and plane B (bit 1), then two zero words that end it.
* . transparent, o outline (colour 1), # red (colour 2), * shine (colour 3)
ball	dc.w	0,0				POS, CTL: written by set_pos
	dc.w	$03c0,$0000		......oooo......
	dc.w	$0c30,$03c0		....oo####oo....
	dc.w	$1308,$0ff0		...o##**####o...
	dc.w	$2704,$1ff8		..o##***#####o..
	dc.w	$4e02,$3ffc		.o##***#######o.
	dc.w	$4c02,$3ffc		.o##**########o.
	dc.w	$8001,$7ffe		o##############o
	dc.w	$8001,$7ffe		o##############o
	dc.w	$8001,$7ffe		o##############o
	dc.w	$8003,$7ffc		o#############oo
	dc.w	$4006,$3ff8		.o###########oo.
	dc.w	$400e,$3ff0		.o##########ooo.
	dc.w	$203c,$1fc0		..o#######oooo..
	dc.w	$10f8,$0f00		...o####ooooo...
	dc.w	$0ff0,$0000		....oooooooo....
	dc.w	$03c0,$0000		......oooo......
	dc.w	0,0				the end of the list
empty	dc.w	0,0

	section	screen,bss_c			chip RAM, not stored in the file
plane	ds.b	ROW*SCREEN_H
