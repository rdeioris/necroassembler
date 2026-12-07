* Copper list: raster bars and a split screen, from a list the CPU never touches again.
* The copper, Agnus' co-processor, runs a list of instructions in step with the beam:
* here it changes the background colour on every line of six bars, then, below line 255,
* points the bitplane at a second picture and changes the colours: a split screen.
*
*	necro -t amiga -o copperlist.exe examples/amiga/copperlist.s
*
* A copper instruction is two words:
*
*	MOVE	register offset (even, $040 and above), value: writes the value to the
*		custom register, e.g. COLOR00,$0f00 makes the background red.
*	WAIT	$VVHH, $FFFE: waits until the beam reaches line VV (bits 7-0 of the line)
*		and horizontal position HH (bit 0 set: that is what makes it a WAIT); the
*		second word is a mask, $FFFE comparing every bit. $2C07,$FFFE waits for the
*		start of line $2C, the first line of the standard display.
*
* The copper restarts from COP1LC at every vertical blank, so a list describes one frame
* and repeats by itself. A WAIT holds 8 bits of the line: to reach lines 256-312, wait
* for the end of line 255 first ($FFDF,$FFFE), then for the line number minus 256. A
* WAIT for $FFFF,$FFFE never comes true: it ends the list.

ROW		equ	40
TOP_H		equ	220			lines of the top picture
PANEL_H		equ	36			and of the panel below the split
BACK		equ	$012			the background between the bars

	section	main,code_c

start	lea	CUSTOM,a6
	move.w	#$7fff,INTENA(a6)
	move.w	#$7fff,INTREQ(a6)
	move.w	#$7fff,DMACON(a6)

	move.l	#top,d0				the two pictures' addresses go into the
	lea	topptr,a0			list: the only part of it known only
	bsr.s	setptr				once the program has been loaded
	move.l	#panel,d0
	lea	panelptr,a0
	bsr.s	setptr

	lea	t_title,a0			the text
	lea	top+12*ROW+1,a1
	bsr.s	print
	lea	t_cpu,a0
	lea	top+204*ROW+4,a1
	bsr.s	print
	lea	t_split,a0
	lea	panel+14*ROW+3,a1
	bsr.s	print

	move.l	#copper,COP1LC(a6)		the list's address,
	move.w	d0,COPJMP1(a6)			start it now (then at every frame)
	move.w	#$8380,DMACON(a6)		SET | DMAEN | BPLEN | COPEN
forever	bra.s	forever				nothing left for the CPU to do

* Writes the address d0 into the MOVE pair at a0 (BPL1PTH, then BPL1PTL).
setptr	move.w	d0,6(a0)
	swap	d0
	move.w	d0,2(a0)
	rts

* Prints the zero-terminated text at a0 into a plane from address a1.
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

* The list. It must be in chip RAM: the copper reads it by DMA.
copper	dc.w	DIWSTRT,$2c81,DIWSTOP,$2cc1	the display: 320x256 from line $2c
	dc.w	DDFSTRT,$0038,DDFSTOP,$00d0
	dc.w	BPLCON0,$1200			one bitplane
	dc.w	BPLCON1,0,BPLCON2,0,BPL1MOD,0
	dc.w	COLOR00,BACK,COLOR01,$fff	white text
topptr	dc.w	BPL1PTH,0,BPL1PTL,0		the top picture: the plane pointer is
*						reloaded at every frame
* the bars: on each line a WAIT for its start, then a MOVE to COLOR00
	dc.w	$5407,$fffe,COLOR00,$310		red bar, display line 40
	dc.w	$5507,$fffe,COLOR00,$611
	dc.w	$5607,$fffe,COLOR00,$921
	dc.w	$5707,$fffe,COLOR00,$c22
	dc.w	$5807,$fffe,COLOR00,$f65
	dc.w	$5907,$fffe,COLOR00,$c22
	dc.w	$5a07,$fffe,COLOR00,$921
	dc.w	$5b07,$fffe,COLOR00,$611
	dc.w	$5c07,$fffe,COLOR00,$310
	dc.w	$5d07,$fffe,COLOR00,BACK
	dc.w	$6e07,$fffe,COLOR00,$320		orange bar, display line 66
	dc.w	$6f07,$fffe,COLOR00,$640
	dc.w	$7007,$fffe,COLOR00,$951
	dc.w	$7107,$fffe,COLOR00,$c71
	dc.w	$7207,$fffe,COLOR00,$fc4
	dc.w	$7307,$fffe,COLOR00,$c71
	dc.w	$7407,$fffe,COLOR00,$951
	dc.w	$7507,$fffe,COLOR00,$640
	dc.w	$7607,$fffe,COLOR00,$320
	dc.w	$7707,$fffe,COLOR00,BACK
	dc.w	$8807,$fffe,COLOR00,$331		yellow bar, display line 92
	dc.w	$8907,$fffe,COLOR00,$661
	dc.w	$8a07,$fffe,COLOR00,$982
	dc.w	$8b07,$fffe,COLOR00,$cb2
	dc.w	$8c07,$fffe,COLOR00,$ff6
	dc.w	$8d07,$fffe,COLOR00,$cb2
	dc.w	$8e07,$fffe,COLOR00,$982
	dc.w	$8f07,$fffe,COLOR00,$661
	dc.w	$9007,$fffe,COLOR00,$331
	dc.w	$9107,$fffe,COLOR00,BACK
	dc.w	$a207,$fffe,COLOR00,$131		green bar, display line 118
	dc.w	$a307,$fffe,COLOR00,$162
	dc.w	$a407,$fffe,COLOR00,$282
	dc.w	$a507,$fffe,COLOR00,$2b3
	dc.w	$a607,$fffe,COLOR00,$6f7
	dc.w	$a707,$fffe,COLOR00,$2b3
	dc.w	$a807,$fffe,COLOR00,$282
	dc.w	$a907,$fffe,COLOR00,$162
	dc.w	$aa07,$fffe,COLOR00,$131
	dc.w	$ab07,$fffe,COLOR00,BACK
	dc.w	$bc07,$fffe,COLOR00,$123		blue bar, display line 144
	dc.w	$bd07,$fffe,COLOR00,$136
	dc.w	$be07,$fffe,COLOR00,$259
	dc.w	$bf07,$fffe,COLOR00,$26c
	dc.w	$c007,$fffe,COLOR00,$6bf
	dc.w	$c107,$fffe,COLOR00,$26c
	dc.w	$c207,$fffe,COLOR00,$259
	dc.w	$c307,$fffe,COLOR00,$136
	dc.w	$c407,$fffe,COLOR00,$123
	dc.w	$c507,$fffe,COLOR00,BACK
	dc.w	$d607,$fffe,COLOR00,$213		purple bar, display line 170
	dc.w	$d707,$fffe,COLOR00,$426
	dc.w	$d807,$fffe,COLOR00,$729
	dc.w	$d907,$fffe,COLOR00,$93c
	dc.w	$da07,$fffe,COLOR00,$e7f
	dc.w	$db07,$fffe,COLOR00,$93c
	dc.w	$dc07,$fffe,COLOR00,$729
	dc.w	$dd07,$fffe,COLOR00,$426
	dc.w	$de07,$fffe,COLOR00,$213
	dc.w	$df07,$fffe,COLOR00,BACK

* The split, at display line 220: line $2c + 220 = 264, past 255.
	dc.w	$ffdf,$fffe			wait for the end of line 255
	dc.w	$0707,$fffe			line 263 (256 + 7)
	dc.w	COLOR00,$fd0			a yellow line between the two parts
	dc.w	$0807,$fffe			line 264: the panel
	dc.w	COLOR00,$223,COLOR01,$fd0
panelptr
	dc.w	BPL1PTH,0,BPL1PTL,0		the plane now comes from the panel:
*						Denise just goes on fetching from there
	dc.w	$ffff,$fffe			the end

t_title	dc.b	'THE COPPER CHANGES COLOUR 0 EACH LINE',0
t_cpu	dc.b	'THE CPU DOES NOTHING AFTER SETUP',0
t_split	dc.b	'SPLIT: A NEW PLANE, NEW COLOURS',0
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

	section	pictures,bss_c
top	ds.b	ROW*TOP_H
panel	ds.b	ROW*PANEL_H
