* Interrupts: a vertical blank, a copper and a CIA timer interrupt doing all the work.
* The main program sleeps in STOP. Every frame the VERTB handler counts, moves a copper
* bar and the copper's interrupt line; the copper raises COPER on that line, where the
* handler changes the background colour; CIA-A's timer A runs a stopwatch at 100 Hz.
*
*	necro -t amiga -o interrupts.exe examples/amiga/interrupts.s
*
* Paula gathers the Amiga's interrupt sources and passes them to the 68000 on levels 1
* to 6; each level has its own autovector, so a handler first reads INTREQR to see
* which source it was, and clears it in INTREQ (writing the bit with bit 15 clear):
*	level 2	($68)	PORTS: CIA-A (timers, keyboard) and expansion
*	level 3	($6C)	VERTB (start of the vertical blank), COPER (the copper), BLIT
*	level 4	($70)	AUD0-AUD3
* A source interrupts only if its bit and INTEN (bit 14) are set in INTENA. The CIAs have
* their own enable and request register, ICR: reading it says which of the CIA's sources
* fired, and clears them.
*
* The vectors are written directly at $68 and $6C, which needs supervisor mode: a
* program started from AmigaOS runs in user mode, so it takes the TRAP #0 vector, whose
* handler runs in supervisor mode, and never returns.

ROW		equ	40
HEIGHT		equ	256
TOP_COLOUR	equ	$123
LOW_COLOUR	equ	$413			the colour the COPER handler writes
BAR_Y		equ	56			the bar bounces down from here
SPLIT_Y		equ	165			the split moves around here

* CIA-A's registers, $100 apart from $BFE001
CIAA_TALO	equ	CIAA+$400		timer A, low and high byte
CIAA_TAHI	equ	CIAA+$500
CIAA_ICR	equ	CIAA+$d00		interrupt control
CIAA_CRA	equ	CIAA+$e00		control register A
TIMER		equ	7094			709379 Hz (the E clock, PAL) / 100

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	move.l	#super,$80			the TRAP #0 vector
	trap	#0				go on in supervisor mode
super	move.w	#$2700,sr			no interrupts while we set up

	lea	planeptr,a0
	move.l	#plane,d0
	move.w	d0,6(a0)
	swap	d0
	move.w	d0,2(a0)
	lea	texts,a4
.label	move.w	(a4)+,d0
	bmi.s	.texts_done
	lea	plane,a1
	add.w	d0,a1
	move.l	a4,a0
	bsr	print
	move.l	a0,d0
	addq.l	#1,d0
	and.w	#$fffe,d0
	move.l	d0,a4
	bra.s	.label
.texts_done

	move.b	#$7f,CIAA_ICR			bit 7 clear: disable all CIA-A sources
	move.b	CIAA_ICR,d0			and clear any pending one
	move.b	#TIMER&$ff,CIAA_TALO		the timer's start value: it counts down
	move.b	#TIMER>>8,CIAA_TAHI		and reloads it when it reaches 0
	move.b	#$11,CIAA_CRA			LOAD it now, START, continuous, E clock
	move.b	#$81,CIAA_ICR			bit 7 set: enable timer A (bit 0)

	move.l	#level2,$68			the autovectors
	move.l	#level3,$6c
	move.l	#copper,COP1LC(a6)
	move.w	d0,COPJMP1(a6)
	move.w	#$8380,DMACON(a6)		SET | DMAEN | BPLEN | COPEN
	move.w	#$c038,INTENA(a6)		SET | INTEN | VERTB | COPER | PORTS
	move.w	#$2000,sr			accept interrupts of every level

sleep	stop	#$2000				wait for an interrupt, then again
	bra.s	sleep

* Level 3: the vertical blank and the copper.
level3	movem.l	d0-d3/a0-a3/a6,-(sp)
	lea	CUSTOM,a6
	move.w	INTREQR(a6),d0
	btst	#4,d0				COPER: the copper reached the split
	beq.s	.vertb
	move.w	#$0010,INTREQ(a6)		clear it, or it fires again at once
	move.w	#LOW_COLOUR,COLOR00(a6)		the CPU changes the colour a little
.vertb	btst	#5,d0				after the line starts: see the edge
	beq	.done
	move.w	#$0020,INTREQ(a6)
	addq.w	#1,frames

	lea	sine,a0				the bar bounces: |sin|
	move.w	frames,d0
	add.w	d0,d0
	and.w	#127,d0
	move.b	0(a0,d0.w),d0
	ext.w	d0
	lsr.w	#2,d0				0..31
	neg.w	d0
	add.w	#BAR_Y+$2c+32,d0		d0 = top line of the bar
	lea	bar,a1				the bar's WAITs: line in the high byte
	moveq	#4-1,d1
	lea	barlines,a2
.bar	move.w	d0,d2
	add.w	(a2)+,d2
	lsl.w	#8,d2
	move.b	#$07,d2
	move.w	d2,(a1)
	addq.l	#8,a1
	dbra	d1,.bar

	move.w	frames,d0			the split goes up and down
	and.w	#255,d0
	move.b	0(a0,d0.w),d0
	ext.w	d0
	asr.w	#2,d0				-32..31
	add.w	#SPLIT_Y+$2c,d0
	lsl.w	#8,d0
	move.b	#$07,d0
	move.w	d0,split

	move.w	frames,d0			the frame counter
	lea	framedigits,a0
	moveq	#5,d1
	bsr	decimal
	lea	framedigits,a0
	lea	plane+44*ROW+21,a1
	bsr	print
.done	movem.l	(sp)+,d0-d3/a0-a3/a6
	rte

* Level 2: CIA-A. Reading ICR acknowledges the CIA; then PORTS is cleared in INTREQ.
level2	movem.l	d0-d3/a0-a3/a6,-(sp)
	lea	CUSTOM,a6
	move.b	CIAA_ICR,d0			which sources: bit 0 = timer A
	move.w	#$0008,INTREQ(a6)
	btst	#0,d0
	beq.s	.done
	move.l	hundredths,d0			the stopwatch: MM:SS.HH
	addq.l	#1,d0
	cmp.l	#60*60*100,d0
	bne.s	.time
	moveq	#0,d0
.time	move.l	d0,hundredths
	divu	#100,d0				seconds, remainder hundredths
	move.l	d0,d3
	swap	d3
	lea	stopwatch+6,a0
	move.w	d3,d0
	moveq	#2,d1
	bsr.s	decimal
	move.l	hundredths,d0
	divu	#100,d0
	and.l	#$ffff,d0
	divu	#60,d0				minutes, remainder seconds
	move.l	d0,d3
	lea	stopwatch,a0
	moveq	#2,d1
	bsr.s	decimal
	swap	d3
	lea	stopwatch+3,a0
	move.w	d3,d0
	moveq	#2,d1
	bsr.s	decimal
	lea	stopwatch,a0
	lea	plane+228*ROW+16,a1
	bsr.s	print
.done	movem.l	(sp)+,d0-d3/a0-a3/a6
	rte

* Writes d0 (a word) as d1 decimal digits at a0.
decimal	add.w	d1,a0
	subq.w	#1,d1
.digit	and.l	#$ffff,d0
	divu	#10,d0				quotient in the low word, remainder high
	swap	d0
	add.b	#'0',d0
	move.b	d0,-(a0)
	swap	d0
	dbra	d1,.digit
	rts

* Prints the zero-terminated text at a0 into the plane from address a1; a0 ends after
* it. Only registers and the stack: the handlers can interrupt each other in it.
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
	dc.w	BPLCON0,$1200,BPLCON1,0,BPLCON2,0,BPL1MOD,0
	dc.w	COLOR00,TOP_COLOUR,COLOR01,$eee	the top colour again, every frame
planeptr
	dc.w	BPL1PTH,0,BPL1PTL,0
bar	dc.w	$6407,$fffe,COLOR00,$a40	the bar: its WAIT lines are rewritten
	dc.w	$6607,$fffe,COLOR00,$fc6	by the VERTB handler
	dc.w	$6907,$fffe,COLOR00,$a40
	dc.w	$6b07,$fffe,COLOR00,TOP_COLOUR
split	dc.w	$d007,$fffe			wait for the split line,
	dc.w	INTREQ,$8010			then raise COPER: SET | COPER
	dc.w	$ffff,$fffe

barlines	dc.w	0,2,5,7			the bar's colour changes

texts	dc.w	8*ROW+1
	dc.b	'THE CPU WAITS IN STOP, INTERRUPTS WORK',0
	even
	dc.w	32*ROW+3
	dc.b	'VERTB, LEVEL 3: EVERY FRAME',0
	even
	dc.w	44*ROW+14
	dc.b	'FRAME',0
	even
	dc.w	112*ROW+3
	dc.b	'COPER, LEVEL 3: FROM THE COPPER',0
	even
	dc.w	212*ROW+3
	dc.b	'CIA-A TIMER A, LEVEL 2: 100 HZ',0
	even
	dc.w	-1

framedigits	dc.b	'00000',0
stopwatch	dc.b	'00:00.00',0
	even

sine	dc.b	0,3,6,9,12,16,19,22,25,28,31,34,37,40,43,46
	dc.b	49,51,54,57,60,63,65,68,71,73,76,78,81,83,85,88
	dc.b	90,92,94,96,98,100,102,104,106,107,109,111,112,113,115,116
	dc.b	117,118,120,121,122,122,123,124,125,125,126,126,126,127,127,127
	dc.b	127,127,127,127,126,126,126,125,125,124,123,122,122,121,120,118
	dc.b	117,116,115,113,112,111,109,107,106,104,102,100,98,96,94,92
	dc.b	90,88,85,83,81,78,76,73,71,68,65,63,60,57,54,51
	dc.b	49,46,43,40,37,34,31,28,25,22,19,16,12,9,6,3
	dc.b	0,-3,-6,-9,-12,-16,-19,-22,-25,-28,-31,-34,-37,-40,-43,-46
	dc.b	-49,-51,-54,-57,-60,-63,-65,-68,-71,-73,-76,-78,-81,-83,-85,-88
	dc.b	-90,-92,-94,-96,-98,-100,-102,-104,-106,-107,-109,-111,-112,-113,-115,-116
	dc.b	-117,-118,-120,-121,-122,-122,-123,-124,-125,-125,-126,-126,-126,-127,-127,-127
	dc.b	-127,-127,-127,-127,-126,-126,-126,-125,-125,-124,-123,-122,-122,-121,-120,-118
	dc.b	-117,-116,-115,-113,-112,-111,-109,-107,-106,-104,-102,-100,-98,-96,-94,-92
	dc.b	-90,-88,-85,-83,-81,-78,-76,-73,-71,-68,-65,-63,-60,-57,-54,-51
	dc.b	-49,-46,-43,-40,-37,-34,-31,-28,-25,-22,-19,-16,-12,-9,-6,-3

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
plane		ds.b	ROW*HEIGHT
frames		ds.w	1
hundredths	ds.l	1
