* Copper demo for the Amiga 500, in Motorola (Devpac) format.
*
*	necro -t amiga -o copper.exe examples/amiga/copper.s
*
* Every frame the CPU writes a new copper list, one or more instructions per scanline:
*
* - COLOR00 changes on every line: a dark blue gradient with six raster bars on top,
*   moving along a sine wave.
* - A one-bitplane NECROASSEMBLER logo bounces up and down. On each of its lines the
*   copper sets COLOR01 (a rainbow that scrolls through the letters), BPLCON1 (the
*   horizontal fine scroll: a sine wave that wobbles the letters) and BPL1MOD (a modulo
*   of -40 shows the same row of pixels again, stretching the 8x8 font to 4 lines a row).
* - Below the waterline the colours of the lines above it come back upside down, darker,
*   bluer and rippling.
*
* Paula plays a tune on its four channels: a sawtooth bass (0), a chord arpeggio
* changing note every frame (1), drums synthesised at start-up (2) and, from the second
* time round, a lead melody (3). The background flashes on every kick.
*
* The program takes over the hardware and never returns. Two copper lists are used in
* turn: one is shown while the other is written.

TOP		equ	$2c		first display line
LINES		equ	256		display lines, $2c..$12b
BARS		equ	6
BAR_H		equ	15		lines per raster bar
CHARS		equ	14		letters in NECROASSEMBLER
SCALE		equ	4		lines per row of the 8x8 font
LOGO_H		equ	8*SCALE
LOGO_X		equ	(40-CHARS*2)/2	byte offset of the logo in a plane row
HEADER_N	equ	10		register settings at the start of the list
WATER		equ	200		the waterline

STEP_FRAMES	equ	6		frames per 16th note: 125 BPM
SONG_STEPS	equ	64		four bars
ARP_VOL		equ	30
KICK_LEN	equ	2048		drum samples, in bytes
SNARE_LEN	equ	1024
HAT_LEN		equ	512

* Paula registers of channels 1 to 3 (channel 0 is predefined)
AUD1LC		equ	AUD0LC+$10
AUD1LEN		equ	AUD0LEN+$10
AUD1PER		equ	AUD0PER+$10
AUD1VOL		equ	AUD0VOL+$10
AUD2LC		equ	AUD0LC+$20
AUD2LEN		equ	AUD0LEN+$20
AUD2PER		equ	AUD0PER+$20
AUD2VOL		equ	AUD0VOL+$20
AUD3LC		equ	AUD0LC+$30
AUD3LEN		equ	AUD0LEN+$30
AUD3PER		equ	AUD0PER+$30
AUD3VOL		equ	AUD0VOL+$30

* player state
	rsreset
m_tick		rs.w	1		frames left in this step
m_step		rs.w	1		0..SONG_STEPS-1
m_bar		rs.w	1
m_pass		rs.w	1		times through the song
m_arp		rs.w	1		arpeggio note, 0..2
m_bassvol	rs.w	1
m_leadvol	rs.w	1
m_drum		rs.w	1		2: start channel 2, 1: then let it end in silence
m_flash		rs.w	1		background flash, 0..4
m_size		rs.w	0

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)	no interrupts
	move.w	#$7fff,DMACON(a6)	no DMA while we set up
	bsr	draw_logo
	bsr	make_drums

	move.l	#wave_bass,AUD0LC(a6)	the melodic channels loop a 32-byte
	move.l	#wave_arp,AUD1LC(a6)	waveform forever: notes only change
	move.l	#wave_lead,AUD3LC(a6)	the period and the volume
	move.l	#silence,AUD2LC(a6)
	moveq	#16,d0
	move.w	d0,AUD0LEN(a6)
	move.w	d0,AUD1LEN(a6)
	move.w	d0,AUD3LEN(a6)
	move.w	#2,AUD2LEN(a6)
	move.w	periods,d0
	move.w	d0,AUD0PER(a6)
	move.w	d0,AUD1PER(a6)
	move.w	d0,AUD2PER(a6)
	move.w	d0,AUD3PER(a6)
	move.w	#0,AUD0VOL(a6)
	move.w	#ARP_VOL,AUD1VOL(a6)
	move.w	#0,AUD2VOL(a6)
	move.w	#0,AUD3VOL(a6)

	moveq	#0,d7			d7 = frame counter
	lea	copper_a,a5		a5 = list being written
	lea	copper_b,a4		a4 = list being shown
	bsr	build
	move.l	a5,COP1LC(a6)
	move.w	d0,COPJMP1(a6)		start the copper there
	move.w	#$838f,DMACON(a6)	DMA on: copper, bitplanes, audio
	exg	a4,a5

frame	move.l	VPOSR(a6),d0		wait for line 303, below the display
	and.l	#$1ff00,d0
	cmp.l	#303<<8,d0
	bne.s	frame
	addq.w	#1,d7
	bsr	music
	bsr	build
	move.l	a5,COP1LC(a6)		used from the next frame on
	exg	a4,a5
	lea	player,a3		a drum was set up a while ago:
	cmp.w	#2,m_drum(a3)		start it now
	bne	frame
	move.w	#$8004,DMACON(a6)
	move.w	#1,m_drum(a3)
	bra	frame

* One frame of music.
music	lea	player,a3
	lea	periods,a2
	cmp.w	#1,m_drum(a3)		the drum started last frame:
	bne.s	.tick			queue silence after it
	clr.w	m_drum(a3)
	move.l	#silence,AUD2LC(a6)
	move.w	#2,AUD2LEN(a6)

.tick	subq.w	#1,m_tick(a3)
	bpl	.frame
	move.w	#STEP_FRAMES-1,m_tick(a3)
	move.w	m_step(a3),d0
	move.w	d0,d1
	lsr.w	#4,d1
	move.w	d1,m_bar(a3)
	moveq	#15,d2
	and.w	d0,d2			step in the bar

	lea	basspat,a0		bass
	move.b	0(a0,d2.w),d3
	bmi.s	.lead			-1: hold
	lea	bassroot,a0
	add.b	0(a0,d1.w),d3
	ext.w	d3
	add.w	d3,d3
	move.w	0(a2,d3.w),AUD0PER(a6)
	move.w	#64,m_bassvol(a3)

.lead	tst.w	m_pass(a3)		lead, from the second pass
	beq.s	.drums
	lea	melody,a0
	move.b	0(a0,d0.w),d3
	ext.w	d3
	cmp.w	#-1,d3			-1: hold
	beq.s	.drums
	bgt.s	.note
	clr.w	m_leadvol(a3)		-2: rest
	bra.s	.drums
.note	add.w	d3,d3
	move.w	0(a2,d3.w),AUD3PER(a6)
	move.w	#60,m_leadvol(a3)

.drums	lea	drumpat,a0
	moveq	#0,d3
	move.b	0(a0,d2.w),d3
	beq.s	.next
	subq.w	#1,d3
	mulu	#14,d3
	lea	drums,a0
	add.w	d3,a0
	move.w	#$0004,DMACON(a6)	stop channel 2, to restart it
	move.l	(a0)+,AUD2LC(a6)
	move.w	(a0)+,AUD2LEN(a6)
	move.w	(a0)+,AUD2PER(a6)
	move.w	(a0)+,AUD2VOL(a6)
	move.w	(a0)+,d3
	beq.s	.noflash
	move.w	d3,m_flash(a3)
.noflash
	move.w	#2,m_drum(a3)

.next	addq.w	#1,d0
	cmp.w	#SONG_STEPS,d0
	bne.s	.same
	moveq	#0,d0
	addq.w	#1,m_pass(a3)
.same	move.w	d0,m_step(a3)

.frame	move.w	m_bassvol(a3),d0	every frame: envelopes
	subq.w	#3,d0
	bpl.s	.bass
	moveq	#0,d0
.bass	move.w	d0,m_bassvol(a3)
	move.w	d0,AUD0VOL(a6)
	move.w	m_leadvol(a3),d0
	beq.s	.leadv
	subq.w	#1,d0
	cmp.w	#24,d0
	bge.s	.sustain
	moveq	#24,d0
.sustain
	move.w	d0,m_leadvol(a3)
.leadv	move.w	d0,AUD3VOL(a6)

	move.w	m_arp(a3),d0		arpeggio: the next chord note
	addq.w	#1,d0
	cmp.w	#3,d0
	bne.s	.arp
	moveq	#0,d0
.arp	move.w	d0,m_arp(a3)
	move.w	m_bar(a3),d1
	add.w	d1,d0
	add.w	d1,d1
	add.w	d1,d0			bar * 3 + note
	lea	arps,a0
	move.b	0(a0,d0.w),d0
	ext.w	d0
	add.w	d0,d0
	move.w	0(a2,d0.w),AUD1PER(a6)

	tst.w	m_flash(a3)
	beq.s	.done
	subq.w	#1,m_flash(a3)
.done	rts

* Synthesises the drums, all fading out: a kick (a sine wave falling in pitch), a snare
* (noise and a tone) and a hi-hat (noise). They play at low sample rates: the A500's
* fixed low-pass filter would swallow most of the noise above 4.5 kHz.
make_drums
	lea	kick,a0
	lea	sine,a1
	move.l	#193700,d1		phase step: 160 Hz at period 256, 16.16
	moveq	#0,d2			phase
	move.w	#KICK_LEN-1,d3
.kick	move.l	d2,d0
	swap	d0
	and.w	#255,d0
	move.b	0(a1,d0.w),d0
	ext.w	d0
	move.w	d3,d5
	lsr.w	#3,d5			volume 255..0
	muls	d5,d0
	asr.l	#7,d0			louder, clipped
	bsr.s	clip
	move.b	d0,(a0)+
	add.l	d1,d2
	move.l	d1,d0			the pitch falls
	lsr.l	#8,d0
	lsr.l	#1,d0
	sub.l	d0,d1
	dbra	d3,.kick

	move.w	#$ace1,d6		noise seed
	lea	snare,a0		snare: noise and a 208 Hz tone
	moveq	#0,d2
	move.w	#SNARE_LEN-1,d3
.snare	bsr.s	noise
	move.b	0(a1,d2.w),d1
	ext.w	d1
	add.w	d1,d0
	addq.w	#6,d2
	and.w	#255,d2
	move.w	d3,d5
	lsr.w	#2,d5			volume 255..0
	muls	d5,d0
	asr.l	#8,d0
	bsr.s	clip
	move.b	d0,(a0)+
	dbra	d3,.snare

	lea	hat,a0			hi-hat: noise alone
	move.w	#HAT_LEN-1,d3
.hat	bsr.s	noise
	move.w	d3,d5
	lsr.w	#1,d5
	muls	d5,d0
	asr.l	#8,d0
	move.b	d0,(a0)+
	dbra	d3,.hat
	rts

* d0 = the next noise value, -128..127: the high byte of a linear congruential generator
noise	mulu	#25173,d6
	add.w	#13849,d6
	move.w	d6,d0
	asr.w	#8,d0
	rts

* d0 clipped to -128..127
clip	cmp.w	#127,d0
	ble.s	.low
	moveq	#127,d0
	rts
.low	cmp.w	#-128,d0
	bge.s	.ok
	moveq	#-128,d0
.ok	rts

* Draws the logo into the bitplane, every pixel of the font doubled horizontally.
draw_logo
	lea	text,a0
	lea	plane+LOGO_X,a1
	moveq	#CHARS-1,d5
.char	moveq	#0,d0
	move.b	(a0)+,d0
	lsl.w	#3,d0
	lea	font,a2
	add.w	d0,a2
	move.l	a1,a3
	moveq	#7,d6
.row	move.b	(a2)+,d0
	moveq	#0,d1
	moveq	#7,d3
.bit	add.b	d0,d0			next pixel into carry
	scs	d4
	and.w	#3,d4
	add.w	d1,d1
	add.w	d1,d1
	or.w	d4,d1			two pixels out
	dbra	d3,.bit
	move.w	d1,(a3)
	lea	40(a3),a3
	dbra	d6,.row
	addq.l	#2,a1
	dbra	d5,.char
	rts

* Writes the copper list for frame d7 at a5.
build	lea	player,a0
	move.w	m_flash(a0),d3		kick flash: d3 = grey added to the background
	mulu	#$111,d3
	lea	lines,a0		background gradient
	moveq	#0,d0
.bg	move.w	d0,d1
	lsr.w	#5,d1			blue 0..7
	move.w	d0,d2
	lsr.w	#6,d2
	lsl.w	#4,d2			green 0..3
	or.w	d2,d1
	add.w	d3,d1
	move.w	d1,(a0)+
	addq.w	#1,d0
	cmp.w	#LINES,d0
	bne.s	.bg

	lea	sine,a1			raster bars
	lea	bars,a2
	move.w	d7,d5
	add.w	d5,d5
	moveq	#BARS-1,d6
.bar	move.w	d5,d0
	and.w	#255,d0
	move.b	0(a1,d0.w),d0
	ext.w	d0
	muls	#5,d0
	asr.w	#3,d0			-79..79
	add.w	#92,d0
	add.w	d0,d0
	lea	lines,a0
	add.w	d0,a0
	moveq	#BAR_H-1,d1
.barln	move.w	(a2)+,(a0)+
	dbra	d1,.barln
	add.w	#12,d5			the next bar trails behind
	dbra	d6,.bar

	lea	lines+WATER*2,a0	the reflection
	move.l	a0,a2
	move.w	d7,d5
	lsl.w	#2,d5
	moveq	#LINES-WATER-1,d6
.water	move.w	d5,d0
	and.w	#255,d0
	move.b	0(a1,d0.w),d0
	ext.w	d0
	asr.w	#5,d0			ripple: -4..3 lines
	add.w	d0,d0
	move.w	-2(a2,d0.w),d1
	lsr.w	#1,d1
	and.w	#$777,d1		half as bright
	or.w	#$003,d1		and bluer
	move.w	d1,(a0)+
	subq.l	#2,a2
	add.w	#13,d5
	dbra	d6,.water

	move.w	d7,d0			the logo bounces
	add.w	d0,d0
	and.w	#255,d0
	move.b	0(a1,d0.w),d0
	ext.w	d0
	asr.w	#2,d0
	add.w	#100,d0
	move.w	d0,d4			d4 = first logo line
	move.w	d0,d3
	add.w	#LOGO_H,d3		d3 = first line after it

	move.l	a5,a0
	lea	header,a2
	moveq	#HEADER_N-1,d1
.head	move.l	(a2)+,(a0)+
	dbra	d1,.head
	move.l	#plane,d0
	swap	d0
	move.w	#BPL1PTH,(a0)+
	move.w	d0,(a0)+
	swap	d0
	move.w	#BPL1PTH+2,(a0)+
	move.w	d0,(a0)+

	lea	lines,a2
	lea	rainbow,a3
	moveq	#0,d0			d0 = line
.line	move.w	d0,d1
	add.w	#TOP,d1
	cmp.w	#$100,d1
	bne.s	.wait
	move.l	#$ffdffffe,(a0)+	past line 255: wait for its end first
.wait	lsl.w	#8,d1
	or.w	#$07,d1
	move.w	d1,(a0)+		wait for the line
	move.w	#$fffe,(a0)+
	move.w	#COLOR00,(a0)+
	move.w	(a2)+,(a0)+
	cmp.w	d4,d0
	blt	.next
	beq.s	.first
	cmp.w	d3,d0
	blt.s	.logo
	bne	.next
	move.l	#BPLCON0*$10000+$0200,(a0)+	no bitplanes below the logo
	bra	.next
.first	move.l	#BPLCON0*$10000+$1200,(a0)+	one bitplane
	moveq	#SCALE,d2		d2 = lines left in this font row

.logo	move.w	d0,d1
	sub.w	d4,d1			line in the logo
	move.w	d1,d5			wobble
	add.w	d5,d5
	add.w	d7,d5
	add.w	d7,d5
	add.w	d7,d5
	and.w	#255,d5
	move.b	0(a1,d5.w),d5
	ext.w	d5
	add.w	#128,d5
	lsr.w	#5,d5			0..7 pixels
	move.w	d5,d6
	lsl.w	#4,d6
	or.w	d6,d5
	move.w	#BPLCON1,(a0)+
	move.w	d5,(a0)+
	add.w	d7,d1			colour
	and.w	#63,d1
	add.w	d1,d1
	move.w	#COLOR01,(a0)+
	move.w	0(a3,d1.w),(a0)+
	move.w	#BPL1MOD,(a0)+
	subq.w	#1,d2
	bne.s	.again
	moveq	#SCALE,d2
	clr.w	(a0)+			next font row
	bra.s	.next
.again	move.w	#-40,(a0)+		the same row again

.next	addq.w	#1,d0
	cmp.w	#LINES,d0
	bne	.line

	move.l	#$2c07fffe,(a0)+	line $12c: black border below
	move.l	#COLOR00*$10000,(a0)+
	move.l	#$fffffffe,(a0)+	end of the list
	rts

header	dc.w	DIWSTRT,$2c81,DIWSTOP,$2cc1,DDFSTRT,$0038,DDFSTOP,$00d0
	dc.w	BPLCON0,$0200,BPLCON1,0,BPLCON2,0,BPL1MOD,0
	dc.w	COLOR00,0,COLOR01,0

* 8x8 font, only the letters we need: N E C R O A S M B L
font	dc.b	$c6,$e6,$f6,$de,$ce,$c6,$c6,0
	dc.b	$fe,$c0,$c0,$fc,$c0,$c0,$fe,0
	dc.b	$7c,$c6,$c0,$c0,$c0,$c6,$7c,0
	dc.b	$fc,$c6,$c6,$fc,$d8,$cc,$c6,0
	dc.b	$7c,$c6,$c6,$c6,$c6,$c6,$7c,0
	dc.b	$38,$6c,$c6,$c6,$fe,$c6,$c6,0
	dc.b	$7c,$c6,$c0,$7c,$06,$c6,$7c,0
	dc.b	$c6,$ee,$fe,$d6,$c6,$c6,$c6,0
	dc.b	$fc,$c6,$c6,$fc,$c6,$c6,$fc,0
	dc.b	$c0,$c0,$c0,$c0,$c0,$c0,$fe,0

text	dc.b	0,1,2,3,4,5,6,6,1,7,8,9,1,3	N E C R O A S S E M B L E R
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

* raster bars: dark at the edges, a white highlight in the middle
bars	dc.w	$000,$310,$711,$911,$c21,$f33,$f77,$fba,$f77,$f33,$c21,$911,$711,$310,$000
	dc.w	$000,$320,$750,$970,$c80,$fb1,$ff5,$ff9,$ff5,$fb1,$c80,$970,$750,$320,$000
	dc.w	$000,$131,$171,$292,$2c2,$4f4,$8f8,$cfc,$8f8,$4f4,$2c2,$292,$171,$131,$000
	dc.w	$000,$033,$067,$089,$0bc,$1df,$5ff,$9ff,$5ff,$1df,$0bc,$089,$067,$033,$000
	dc.w	$000,$113,$237,$349,$45c,$57f,$abf,$dff,$abf,$57f,$45c,$349,$237,$113,$000
	dc.w	$000,$313,$717,$929,$c2c,$f4f,$f8f,$fcf,$f8f,$f4f,$c2c,$929,$717,$313,$000

rainbow	dc.w	$f77,$f87,$f87,$f97,$fa7,$fb7,$fb7,$fc7,$fd7,$fe7,$fe7,$ff7,$ef7,$df7,$cf7,$cf7
	dc.w	$bf7,$af7,$9f7,$9f7,$8f7,$7f7,$7f7,$7f8,$7f9,$7fa,$7fa,$7fb,$7fc,$7fd,$7fd,$7fe
	dc.w	$7ff,$7ef,$7df,$7df,$7cf,$7bf,$7af,$7af,$79f,$78f,$77f,$77f,$87f,$97f,$97f,$a7f
	dc.w	$b7f,$c7f,$c7f,$d7f,$e7f,$f7f,$f7e,$f7e,$f7d,$f7c,$f7b,$f7b,$f7a,$f79,$f78,$f78

* The song: Am F C G, four bars of 16 steps. Notes count semitones from A1 (see periods).
bassroot	dc.b	0,8,3,10		A1 F2 C2 G2
basspat		dc.b	0,-1,12,-1,0,-1,12,-1,0,-1,12,-1,0,12,0,12
arps		dc.b	24,27,31,20,24,27,27,31,34,22,26,29	A C E, F A C, C E G, G B D
melody		dc.b	43,-1,-1,-1,36,-1,39,-1,43,-1,41,-1,39,-1,38,-1
		dc.b	36,-1,-1,-1,-1,-1,39,-1,44,-1,43,-1,39,-1,36,-1
		dc.b	34,-1,39,-1,43,-1,46,-1,-1,-1,43,-1,46,-1,48,-1
		dc.b	46,-1,-1,-1,41,-1,-1,-1,38,-1,41,-1,34,-1,-2,-1
* 1 kick, 2 snare, 3 hi-hat
drumpat		dc.b	1,0,3,0,2,0,3,0,1,0,3,1,2,0,3,3
* sample, length in words, period, volume, background flash, padding
drums		dc.l	kick
		dc.w	KICK_LEN/2,256,64,4,0
		dc.l	snare
		dc.w	SNARE_LEN/2,400,64,0,0
		dc.l	hat
		dc.w	HAT_LEN/2,180,40,0,0

periods	dc.w	2015,1902,1795,1695,1600,1510,1425,1345,1270,1198,1131,1068
	dc.w	1008,951,898,847,800,755,713,673,635,599,566,534
	dc.w	504,476,449,424,400,377,356,336,317,300,283,267
	dc.w	252,238,224,212,200,189,178,168,159,150,141,133
	dc.w	126

* 32-byte waveforms: a sawtooth, a 25% pulse and a sine with some third harmonic
wave_bass	dc.b	-120,-112,-105,-97,-89,-81,-74,-66,-58,-50,-43,-35,-27,-19,-12,-4
	dc.b	4,12,19,27,35,43,50,58,66,74,81,89,97,105,112,120
wave_arp	dc.b	70,70,70,70,70,70,70,70,-40,-40,-40,-40,-40,-40,-40,-40
	dc.b	-40,-40,-40,-40,-40,-40,-40,-40,-40,-40,-40,-40,-40,-40,-40,-40
wave_lead	dc.b	0,36,66,85,92,89,81,73,70,73,81,89,92,85,66,36
	dc.b	0,-36,-66,-85,-92,-89,-81,-73,-70,-73,-81,-89,-92,-85,-66,-36

* work areas (chip RAM: the whole program is loaded there)
player	ds.b	m_size
silence	ds.w	2
kick	ds.b	KICK_LEN
snare	ds.b	SNARE_LEN
hat	ds.b	HAT_LEN
lines	ds.w	LINES			COLOR00 for every line
plane	ds.b	40*8			the logo bitplane
copper_a	ds.l	1024
copper_b	ds.l	1024
	end
