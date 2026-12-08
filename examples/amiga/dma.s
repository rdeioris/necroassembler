* DMA: DMACON switching the chip bus's DMA channels on and off, two seconds each.
* Everything the custom chips show or play comes from chip RAM by DMA: the bitplanes,
* the copper list, the sprite, the sound sample, and the blitter, which moves the
* sparks up a line every frame. In turn the program turns off the sprites (the ball
* goes), audio channel 0 (silence) and the blitter (the sparks stop); the lights show
* DMACONR, read back every frame.
*
*	necro -t amiga -o dma.exe examples/amiga/dma.s
*
* DMACON is a SET/CLR register: a write with bit 15 set turns on the channels whose bits
* are 1, with bit 15 clear turns them off, and leaves the others alone. DMAEN (bit 9) is
* the master switch over all of them. DMACONR reads them back, with BBUSY (14: the
* blitter is working) and BZERO (13: its last result was all zeros).
*
*	bit 9 DMAEN	master		bit 5 SPREN	sprites
*	bit 8 BPLEN	bitplanes	bit 4 DSKEN	disk
*	bit 7 COPEN	copper		bits 3-0	audio channels 3-0
*	bit 6 BLTEN	blitter
*
* Each scanline has 227 chip bus slots, handed out in a fixed order: refresh, disk,
* audio and sprites take their slots in the horizontal blank, the bitplanes theirs in
* the middle of the line, then the copper and the blitter use what is free, and the
* 68000 gets the rest. Turning a channel off gives its slots back. While a channel is
* off its registers keep their last value: a sprite turned off in the middle of the
* screen leaves its last line repeated down the screen, which is why the changes are
* made in the vertical blank, and a blit started while BLTEN is off waits for it.

ROW		equ	40
HEIGHT		equ	256
PLANE		equ	ROW*HEIGHT
SPARKS_Y	equ	140			the sparks' area: 96 lines
SPARKS_H	equ	96
BALL_H		equ	16
PHASE_FRAMES	equ	100			two seconds

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)		everything off

	lea	planeptrs,a0
	move.l	#planes,d0
	bsr	setptr
	add.l	#PLANE,d0
	bsr	setptr
	lea	sprptrs,a0			sprite 0: the ball, 1-7: empty
	move.l	#ball,d0
	bsr	setptr
	moveq	#7-1,d1
.spr	move.l	#empty,d0
	bsr	setptr
	dbra	d1,.spr

	lea	texts,a4
.label	move.w	(a4)+,d0
	bmi.s	.sound
	lea	planes,a1
	add.w	d0,a1
	move.l	a4,a0
	bsr	print
	move.l	a0,d0
	addq.l	#1,d0
	and.w	#$fffe,d0
	move.l	d0,a4
	bra.s	.label

.sound	move.l	#tone,AUD0LC(a6)		channel 0 loops a square wave
	move.w	#8,AUD0LEN(a6)			16 bytes: 8 words
	move.w	#504,AUD0PER(a6)		3546895 / (16 x 504) = 440 Hz
	move.w	#24,AUD0VOL(a6)
	move.w	#504,AUD0PERcopy
	move.w	#$00ff,ADKCON(a6)

	move.w	#160,ball_x
	move.w	#40,ball_y
	move.w	#2,ball_dx
	move.w	#1,ball_dy
	move.w	#$ace1,seed
	lea	offnames,a0			nothing off yet
	lea	planes+118*ROW+19,a1
	bsr	print
	bsr	wait_frame
	bsr	sprite
	move.l	#copper,COP1LC(a6)
	move.w	d0,COPJMP1(a6)
	move.w	#$83e1,DMACON(a6)		SET | DMAEN | BPLEN | COPEN | BLTEN |
*						SPREN | AUD0EN
loop	bsr	wait_frame
	addq.w	#1,frames
	bsr	phase
	bsr	sprite
	bsr	sparks
	bsr	lights
	bra.s	loop

* Every two seconds: everything on, then one channel off.
phase	moveq	#0,d0
	move.w	frames,d0
	divu	#PHASE_FRAMES,d0
	swap	d0
	tst.w	d0				at the start of a phase
	bne.s	.same
	swap	d0
	and.w	#3,d0
	add.w	d0,d0
	lea	phases,a0
	move.w	#$8061,DMACON(a6)		SET: BLTEN, SPREN, AUD0EN
	move.w	0(a0,d0.w),DMACON(a6)		CLR: this phase's channel
	lea	offnames,a0			its name: 8 bytes each
	add.w	d0,d0
	add.w	d0,d0
	add.w	d0,a0
	lea	planes+118*ROW+19,a1
	bsr	print
.same	move.w	frames,d0			the tone changes twice a second
	and.w	#31,d0
	bne.s	.done
	move.w	#504+400,d0
	sub.w	AUD0PERcopy,d0
	move.w	d0,AUD0PERcopy
	move.w	d0,AUD0PER(a6)
.done	rts

* The ball bounces; its sprite list gets the new position.
sprite	move.w	ball_x,d0
	add.w	ball_dx,d0
	bmi.s	.xturn
	cmp.w	#320-16,d0
	ble.s	.xok
.xturn	neg.w	ball_dx
	move.w	ball_x,d0
.xok	move.w	d0,ball_x
	move.w	ball_y,d1
	add.w	ball_dy,d1
	bmi.s	.yturn
	cmp.w	#HEIGHT-BALL_H,d1
	ble.s	.yok
.yturn	neg.w	ball_dy
	move.w	ball_y,d1
.yok	move.w	d1,ball_y
	add.w	#128,d0				HSTART
	add.w	#$2c,d1				VSTART
	move.w	d1,d2
	add.w	#BALL_H,d2			VSTOP
	move.w	d1,d3				POS
	lsl.w	#8,d3
	move.w	d0,d4
	lsr.w	#1,d4
	move.b	d4,d3
	move.w	d3,ball
	move.w	d2,d3				CTL
	lsl.w	#8,d3
	btst	#8,d1
	beq.s	.v8
	bset	#2,d3
.v8	btst	#8,d2
	beq.s	.e8
	bset	#1,d3
.e8	btst	#0,d0
	beq.s	.h0
	bset	#0,d3
.h0	move.w	d3,ball+2
	rts

* The sparks: the blitter copies lines 1-95 of the area to lines 0-94 (memory to memory,
* 40 bytes x 95 lines, A to D), then the CPU lights a few dots on the last line. The
* copy overlaps itself, which is fine going up: each line is read before it is written.
sparks	btst	#6,DMACONR+1(a6)		BLTEN off: leave them (a blit would
	beq.s	.done				only start once it is back on)
	bsr	bwait
	move.l	#$09f00000,BLTCON0(a6)		A and D, D = A
	move.l	#$ffffffff,BLTAFWM(a6)
	move.l	#0,BLTAMOD(a6)			BLTAMOD and BLTDMOD: 0, whole lines
	move.l	#planes+(SPARKS_Y+1)*ROW,BLTAPTH(a6)
	move.l	#planes+SPARKS_Y*ROW,BLTDPTH(a6)
	move.w	#(SPARKS_H-1)<<6|ROW/2,BLTSIZE(a6)
	bsr	bwait
	lea	planes+(SPARKS_Y+SPARKS_H-1)*ROW,a0
	moveq	#ROW/4-1,d0
.clear	clr.l	(a0)+
	dbra	d0,.clear
	lea	-ROW(a0),a0
	moveq	#3-1,d2				three new sparks
.dot	move.w	seed,d0				a random pixel
	mulu	#25173,d0
	add.w	#13849,d0
	move.w	d0,seed
	lsr.w	#7,d0				0..511
	cmp.w	#320,d0
	bcc.s	.skip
	move.w	d0,d1
	lsr.w	#3,d1
	not.w	d0
	and.w	#7,d0
	bset	d0,0(a0,d1.w)
.skip	dbra	d2,.dot
.done	rts

* The lights: green when DMACONR says the channel is on, red when off.
lights	move.w	DMACONR(a6),d5
	lea	lightbits,a2
	lea	planes+28*ROW+2,a1		first light, plane 1 (even: words)
	moveq	#6-1,d7
.light	move.w	(a2)+,d0
	moveq	#-1,d1				off: planes 1 and 2, colour 3
	btst	d0,d5
	beq.s	.off
	moveq	#0,d1				on: plane 2 alone, colour 2
.off	move.l	a1,a0
	moveq	#8-1,d2
.row	move.w	d1,(a0)
	move.w	#$ffff,PLANE(a0)
	lea	ROW(a0),a0
	dbra	d2,.row
	lea	14*ROW(a1),a1
	dbra	d7,.light
	rts

bwait	btst	#14-8,DMACONR(a6)		BBUSY, tested twice
.busy	btst	#14-8,DMACONR(a6)
	bne.s	.busy
	rts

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

* Prints the zero-terminated text at a0 into plane 1 from address a1; a0 ends after it.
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
	dc.w	BPLCON2,$0024			the ball in front
	dc.w	COLOR00,$113,COLOR01,$eee,COLOR02,$3c4,COLOR03,$c33
	dc.w	COLOR17,$036,COLOR18,$e82,COLOR19,$ffd	the ball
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

* the DMACON bit each phase clears (0: none) and its name, 8 bytes each
phases	dc.w	0,$0020,$0001,$0040
offnames
	dc.b	'NOTHING',0
	dc.b	'SPRITES',0
	dc.b	'AUDIO 0',0
	dc.b	'BLITTER',0
* the DMACONR bits of the lights
lightbits
	dc.w	9,8,7,6,5,0

texts	dc.w	8*ROW+4
	dc.b	'DMACON SWITCHES THE DMA CHANNELS',0
	even
	dc.w	28*ROW+6
	dc.b	'DMAEN   MASTER SWITCH',0
	even
	dc.w	42*ROW+6
	dc.b	'BPLEN   BITPLANES',0
	even
	dc.w	56*ROW+6
	dc.b	'COPEN   COPPER',0
	even
	dc.w	70*ROW+6
	dc.b	'BLTEN   BLITTER',0
	even
	dc.w	84*ROW+6
	dc.b	'SPREN   SPRITES',0
	even
	dc.w	98*ROW+6
	dc.b	'AUD0EN  AUDIO CHANNEL 0',0
	even
	dc.w	118*ROW+10
	dc.b	'NOW OFF:',0
	even
	dc.w	242*ROW+3
	dc.b	'THE BLITTER MOVES THE SPARKS UP',0
	even
	dc.w	-1

* the sample: one cycle of a square wave, 16 bytes
tone	dc.b	60,60,60,60,60,60,60,60,-60,-60,-60,-60,-60,-60,-60,-60

* the ball's sprite list: POS, CTL, 16 lines, end
ball	dc.w	0,0
	dc.w	$07e0,$0000		.....######.....
	dc.w	$1818,$07e0		...##oooooo##...
	dc.w	$2004,$1ff8		..#oooooooooo#..
	dc.w	$4c02,$3ffc		.#ooLLoooooooo#.
	dc.w	$5e02,$3ffc		.#oLLLLooooooo#.
	dc.w	$9e01,$7ffe		#ooLLLLoooooooo#
	dc.w	$8c01,$7ffe		#oooLLooooooooo#
	dc.w	$8001,$7ffe		#oooooooooooooo#
	dc.w	$8001,$7ffe		#oooooooooooooo#
	dc.w	$8001,$7ffe		#oooooooooooooo#
	dc.w	$8003,$7ffc		#ooooooooooooo##
	dc.w	$4002,$3ffc		.#oooooooooooo#.
	dc.w	$4006,$3ff8		.#ooooooooooo##.
	dc.w	$301c,$0fe0		..##ooooooo###..
	dc.w	$1c38,$03c0		...###oooo###...
	dc.w	$07e0,$0000		.....######.....
	dc.w	0,0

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
planes	ds.b	PLANE*2
empty	ds.l	1
frames	ds.w	1
seed	ds.w	1
ball_x	ds.w	1
ball_y	ds.w	1
ball_dx	ds.w	1
ball_dy	ds.w	1
AUD0PERcopy
	ds.w	1			the period last written (AUD0PER is write-only)
