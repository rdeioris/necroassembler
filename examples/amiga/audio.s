* Audio: Ode to Joy on Paula's four channels, each looping a generated waveform.
* Square melody, triangle bass, sawtooth chords and a sine echo, each a 32-byte cycle
* made at start-up and played by audio DMA; the CPU only changes the periods and volumes
* once a frame. The bars show each channel's volume, next to the waveform it plays.
*
*	necro -t amiga -o audio.exe examples/amiga/audio.s
*
* Each channel n has 16 bytes of registers at AUD0LC + n * $10:
*	AUDnLC	the sample's address in chip RAM (a long: two registers)
*	AUDnLEN	its length in words
*	AUDnPER	the period: colour clocks per sample, 3546895 / period samples a second
*		on PAL; a 32-sample cycle at period p is a note of 3546895 / (32 p) Hz
*	AUDnVOL	the volume, 0-64
* Once its bit in DMACON is on, the channel plays the sample from LC for LEN words, then
* starts again: a one-cycle waveform becomes a steady note. A new period or volume takes
* effect at once; a new LC and LEN at the next restart. Channels 0 and 3 are on the
* left, 1 and 2 on the right.

ROW		equ	40
HEIGHT		equ	256
WAVE		equ	32			bytes in a waveform
STEP_FRAMES	equ	9			frames per 8th note
STEPS		equ	64			8 bars of 8 steps

	rsreset					one channel
c_pattern	rs.l	1			its notes: one byte a step, -1 to hold
c_transpose	rs.w	1			semitones added to them
c_delay		rs.w	1			steps late
c_start		rs.w	1			volume at the start of a note
c_decay		rs.w	1			taken off every frame
c_floor		rs.w	1			down to this
c_vol		rs.w	1			the current volume
c_size		rs.w	0

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)
	move.w	#$00ff,ADKCON(a6)		no channel modulates another

* The waveforms, -128..127: what the speaker cone follows over one cycle.
	lea	waves,a0
	moveq	#0,d0				square: half up, half down
.square	moveq	#90,d1
	cmp.w	#WAVE/2,d0
	blt.s	.sq
	moveq	#-90,d1
.sq	move.b	d1,(a0)+
	addq.w	#1,d0
	cmp.w	#WAVE,d0
	bne.s	.square
	moveq	#0,d0				triangle: up, then down
.tri	move.w	d0,d1
	cmp.w	#WAVE/2,d1
	blt.s	.up
	moveq	#WAVE-1,d1
	sub.w	d0,d1
.up	lsl.w	#4,d1
	sub.w	#120,d1
	move.b	d1,(a0)+
	addq.w	#1,d0
	cmp.w	#WAVE,d0
	bne.s	.tri
	moveq	#0,d0				sawtooth: a ramp
.saw	move.w	d0,d1
	lsl.w	#3,d1
	sub.w	#124,d1
	move.b	d1,(a0)+
	addq.w	#1,d0
	cmp.w	#WAVE,d0
	bne.s	.saw
	lea	sine,a1				sine: every 8th entry of the table
	moveq	#WAVE-1,d0
.sine	move.b	(a1),(a0)+
	addq.l	#8,a1
	dbra	d0,.sine

* Each channel loops its waveform: LC and LEN are set once, for good.
	lea	AUD0LC(a6),a1
	move.l	#waves,d0
	moveq	#4-1,d1
.chan	move.l	d0,(a1)				AUDnLC
	move.w	#WAVE/2,4(a1)			AUDnLEN, in words
	move.w	#400,6(a1)			AUDnPER
	move.w	#0,8(a1)				AUDnVOL: silent until the first note
	add.l	#WAVE,d0
	lea	$10(a1),a1
	dbra	d1,.chan

	lea	planeptrs,a0
	move.l	#planes,d0
	bsr	setptr
	add.l	#ROW*HEIGHT,d0
	bsr	setptr
	lea	texts,a4			the text
.label	move.w	(a4)+,d0
	bmi.s	.plots
	lea	planes,a1
	add.w	d0,a1
	move.l	a4,a0
	bsr	print
	move.l	a0,d0				after the text, to a word boundary
	addq.l	#1,d0
	and.w	#$fffe,d0
	move.l	d0,a4
	bra.s	.label

* The waveforms drawn on the right: 2 pixels a sample, in colour 3 (both planes).
.plots	lea	waves,a0
	lea	planes+40*ROW,a2		top of the first plot
	lea	ROW*HEIGHT(a2),a3		the same in plane 2
	moveq	#4-1,d7
.plot	moveq	#0,d0				d0 = sample
.dot	move.b	(a0)+,d1
	ext.w	d1
	asr.w	#3,d1				-16..15
	neg.w	d1
	add.w	#16,d1				line: high samples at the top
	mulu	#ROW,d1
	move.w	d0,d2
	lsr.w	#2,d2				4 samples a byte
	add.w	#30,d2				from byte 30 (pixel 240)
	add.w	d2,d1
	moveq	#3,d2
	and.w	d0,d2
	add.w	d2,d2
	move.b	#$c0,d3
	lsr.b	d2,d3				two pixels
	or.b	d3,0(a2,d1.w)			plane 1
	or.b	d3,0(a3,d1.w)			plane 2
	addq.w	#1,d0
	cmp.w	#WAVE,d0
	bne.s	.dot
	lea	48*ROW(a2),a2
	lea	48*ROW(a3),a3
	dbra	d7,.plot

	move.l	#copper,COP1LC(a6)
	move.w	d0,COPJMP1(a6)
	move.w	#$838f,DMACON(a6)		SET | DMAEN | BPLEN | COPEN | AUD0-AUD3

loop	bsr	wait_frame
	bsr	music
	bsr	bars
	bra.s	loop

* One frame of music: on a new step, each channel whose pattern has a note there gets its
* period and full volume; then every volume decays.
music	lea	channels,a2
	lea	AUD0LC(a6),a1
	subq.w	#1,tick
	bpl.s	.decay
	move.w	#STEP_FRAMES-1,tick
	moveq	#4-1,d7
.note	move.w	step,d0
	sub.w	c_delay(a2),d0
	and.w	#STEPS-1,d0
	move.l	c_pattern(a2),a0
	move.b	0(a0,d0.w),d0
	ext.w	d0
	bmi.s	.hold				-1: the note goes on
	add.w	c_transpose(a2),d0
	add.w	d0,d0
	lea	periods,a0
	move.w	0(a0,d0.w),6(a1)		AUDnPER: the new pitch
	move.w	c_start(a2),c_vol(a2)
.hold	lea	c_size(a2),a2
	lea	$10(a1),a1
	dbra	d7,.note
	move.w	step,d0
	addq.w	#1,d0
	and.w	#STEPS-1,d0
	move.w	d0,step
	lea	channels,a2
	lea	AUD0LC(a6),a1

.decay	moveq	#4-1,d7
.chan	move.w	c_vol(a2),d0
	sub.w	c_decay(a2),d0
	cmp.w	c_floor(a2),d0
	bge.s	.vol
	move.w	c_floor(a2),d0
.vol	move.w	d0,c_vol(a2)
	move.w	d0,8(a1)			AUDnVOL
	lea	c_size(a2),a2
	lea	$10(a1),a1
	dbra	d7,.chan
	rts

* The volume bars: 3 pixels per volume step, in plane 2 (colour 2), 10 lines high.
bars	lea	channels,a2
	lea	planes+ROW*HEIGHT+56*ROW+1,a0	the first bar, in plane 2
	moveq	#4-1,d7
.chan	moveq	#10-1,d6
	move.l	a0,a1
.line	move.w	c_vol(a2),d0
	mulu	#3,d0				d0 = width in pixels
	moveq	#25-1,d1			25 bytes
.bits	moveq	#-1,d2				8 pixels or more: a full byte
	cmp.w	#8,d0
	bge.s	.put
	moveq	#0,d2				none
	tst.w	d0
	ble.s	.put
	move.w	#$ff00,d2			1-7: the top d0 bits
	lsr.w	d0,d2
.put	move.b	d2,(a1)+
	subq.w	#8,d0
	dbra	d1,.bits
	lea	ROW-25(a1),a1
	dbra	d6,.line
	lea	c_size(a2),a2
	lea	48*ROW(a0),a0
	dbra	d7,.chan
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
	dc.w	BPLCON0,$2200,BPLCON1,0,BPLCON2,0,BPL1MOD,0,BPL2MOD,0
	dc.w	COLOR00,$112,COLOR01,$ccd,COLOR02,$4c6,COLOR03,$fc4
planeptrs
	dc.w	BPL1PTH,0,BPL1PTL,0
	dc.w	BPL2PTH,0,BPL2PTL,0
	dc.w	$ffff,$fffe

* pattern, transpose, delay, start volume, decay, floor, volume
channels
	dc.l	melody				0: square, the tune
	dc.w	0,0,56,1,26,0
	dc.l	bass				1: triangle, the bass
	dc.w	0,0,64,2,20,0
	dc.l	chords				2: sawtooth, plucked chords
	dc.w	0,0,30,3,0,0
	dc.l	melody				3: sine, the tune an octave up and
	dc.w	12,3,26,1,0,0			3 steps late

* Notes count semitones from A1 (55 Hz): 27 is middle C, 31 E, 34 G.
melody	dc.b	31,-1,31,-1,32,-1,34,-1,34,-1,32,-1,31,-1,29,-1
	dc.b	27,-1,27,-1,29,-1,31,-1,31,-1,-1,29,29,-1,-1,-1
	dc.b	31,-1,31,-1,32,-1,34,-1,34,-1,32,-1,31,-1,29,-1
	dc.b	27,-1,27,-1,29,-1,31,-1,29,-1,-1,27,27,-1,-1,-1
bass	dc.b	15,-1,-1,-1,22,-1,-1,-1,10,-1,-1,-1,17,-1,-1,-1
	dc.b	15,-1,-1,-1,22,-1,-1,-1,10,-1,-1,-1,17,-1,-1,-1
	dc.b	15,-1,-1,-1,22,-1,-1,-1,10,-1,-1,-1,17,-1,-1,-1
	dc.b	15,-1,-1,-1,22,-1,-1,-1,10,-1,-1,-1,15,-1,-1,-1
chords	dc.b	27,31,34,31,27,31,34,31,22,26,29,26,22,26,29,26
	dc.b	27,31,34,31,27,31,34,31,22,26,29,26,22,26,29,26
	dc.b	27,31,34,31,27,31,34,31,22,26,29,26,22,26,29,26
	dc.b	27,31,34,31,27,31,34,31,22,26,29,26,27,31,34,31

* periods of the notes from A1 to A5 for a 32-byte cycle: 3546895 / (32 x Hz)
periods	dc.w	2015,1902,1795,1695,1600,1510,1425,1345,1270,1198,1131,1068
	dc.w	1008,951,898,847,800,755,713,673,635,599,566,534
	dc.w	504,476,449,424,400,377,356,336,317,300,283,267
	dc.w	252,238,224,212,200,189,178,168,159,150,141,133
	dc.w	126

* offset (line * 40 + byte), text
texts	dc.w	12*ROW+3
	dc.b	'PAULA: FOUR CHANNELS OF SAMPLE DMA',0
	even
	dc.w	44*ROW+1
	dc.b	'0 SQUARE - MELODY',0
	even
	dc.w	92*ROW+1
	dc.b	'1 TRIANGLE - BASS',0
	even
	dc.w	140*ROW+1
	dc.b	'2 SAWTOOTH - CHORDS',0
	even
	dc.w	188*ROW+1
	dc.b	'3 SINE - ECHO',0
	even
	dc.w	238*ROW+2
	dc.b	'EACH LOOPS A 32-BYTE WAVE BY DMA',0
	even
	dc.w	-1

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
planes	ds.b	ROW*HEIGHT*2
waves	ds.b	WAVE*4			Paula reads them: chip RAM
tick	ds.w	1
step	ds.w	1
