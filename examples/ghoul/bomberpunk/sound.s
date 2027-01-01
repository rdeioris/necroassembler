; Bomberpunk's sound program, for the Z80: two songs of eight tracks on the YM2610's timer, and the effects.
; The FM has the bass, two chords and the lead, the SSG the arpeggio and its echo, and ADPCM-A the rest.
;
; Commands: $10 the title's song, $11 the match's, $12 silence, $13 faster from here, $20-$27 a sample. Two
; are the system ROM's: 1 asks the program to wait in RAM while the MVS changes the board's ROMs for the
; cartridge's, and 3 to start over.

COMMAND	equ	$00			; read: the 68000's byte, write: clears it
YM	equ	$04			; $04 and $05: a register's number and its value, $06 and $07: the second half's
NMI_ON	equ	$08
REPLY	equ	$0C			; what the 68000 reads in REG_SOUND

command	equ	$F800			; the last command, 0 once it is taken
playing	equ	$F801
ticks	equ	$F802			; to the next step
step	equ	$F803			; ticks in a step
song	equ	$F804			; the tracks being played
volumes	equ	$F806			; the SSG's channels A and B
state	equ	$F808			; each track's place in its data, and the steps its note has left

TICK	equ	204			; timer B counts (256 - n) * 16 samples of 18 us: 15 ms
TRACKS	equ	9
ENTRY	equ	5			; bytes of a track in a song's table

	di
	jp	begin

	.org	$38
	jp	irq

	.org	$66
	push	af
	in	a,(COMMAND)
	cp	1
	jr	z,.wait
	cp	3
	jr	z,.over
	ld	(command),a
	pop	af
	retn
.over:	ld	sp,$FFFC
	ld	hl,begin
	push	hl
	retn
; The loop is in RAM, at $FFFD: a JP $FFFD
.wait:	xor	a
	out	(COMMAND),a
	ld	sp,$FFFC
	ld	hl,.in_ram
	push	hl
	retn
.in_ram:	di				; the RETN put the interrupts back as they were
	ld	hl,$FFFD
	ld	(hl),$C3
	ld	($FFFE),hl
	ld	a,1
	out	(REPLY),a
	jp	$FFFD

begin:	di
	ld	sp,$FFFC
	im	1
	ld	hl,$F800			; clear the RAM but its last bytes
	ld	de,$F801
	ld	bc,$7F0
	ld	(hl),0
	ldir
	ld	hl,silence
	call	ym_list
	ld	de,$00<<8 | $BF			; ADPCM-A's channels off
	call	ym_b
	ld	de,$01<<8 | $3F			; and its volume up
	call	ym_b
	ld	hl,instruments
	ld	b,0
.voice:	push	hl
	ld	e,(hl)
	inc	hl
	ld	d,(hl)
	ex	de,hl
	call	instrument
	pop	hl
	inc	hl
	inc	hl
	inc	b
	bit	2,b
	jr	z,.voice
	ld	de,$26<<8 | TICK
	call	ym_a
	ld	de,$27<<8 | $2A
	call	ym_a
	xor	a
	out	(COMMAND),a
	out	(REPLY),a
	out	(NMI_ON),a
	ei

; The commands. The interrupt also writes to the chip: not while this does
.loop:	ld	hl,command
	ld	a,(hl)
	or	a
	jr	z,.loop
	ld	(hl),0
	di
	call	obey
	ei
	jr	.loop

obey:	cp	$20
	jr	nc,.effect
	cp	$10
	ld	hl,title_tracks
	ld	c,9
	jp	z,start_song
	cp	$11
	ld	hl,battle_tracks
	ld	c,7
	jp	z,start_song
	cp	$13
	jr	z,.faster
	cp	$12
	ret	nz
	xor	a
	ld	(playing),a
	ld	hl,silence
	jp	ym_list
.faster:	ld	a,5
	ld	(step),a
	ret
.effect:	and	7
	jp	sample

; The song at HL, with C ticks a step
start_song:	ld	(song),hl
	ld	a,c
	ld	(step),a
	push	hl
	ld	hl,silence
	call	ym_list
	pop	hl
	ld	de,state
	ld	b,TRACKS
.track:	ld	a,(hl)
	ld	(de),a
	inc	hl
	inc	de
	ld	a,(hl)
	ld	(de),a
	inc	de
	ld	a,1				; its first note comes with the first step
	ld	(de),a
	inc	de
	inc	hl
	inc	hl
	inc	hl
	inc	hl
	djnz	.track
	ld	a,1
	ld	(ticks),a
	ld	(playing),a
	ret

irq:	push	af
	push	bc
	push	de
	push	hl
	push	ix
	push	iy
	ld	de,$27<<8 | $2A			; the flag down, and on with the interrupts
	call	ym_a
	call	fade
	ld	a,(playing)
	or	a
	call	nz,tick
	pop	iy
	pop	ix
	pop	hl
	pop	de
	pop	bc
	pop	af
	ei
	reti

tick:	ld	hl,ticks
	dec	(hl)
	ret	nz
	ld	a,(step)
	ld	(hl),a
	ld	ix,state
	ld	iy,(song)
	ld	b,TRACKS
.track:	push	bc
	dec	(ix+2)
	jr	nz,.same
	ld	l,(ix+0)
	ld	h,(ix+1)
	ld	a,(hl)
	inc	a
	jr	nz,.read
	ld	l,(iy+0)			; the end: over again
	ld	h,(iy+1)
.read:	ld	c,(hl)
	inc	hl
	ld	a,(hl)
	inc	hl
	ld	(ix+2),a
	ld	(ix+0),l
	ld	(ix+1),h
	ld	a,c
	or	a
	jr	z,.same
	ld	b,(iy+4)
	ld	l,(iy+2)
	ld	h,(iy+3)
	call	.play
.same:	ld	de,3
	add	ix,de
	ld	de,ENTRY
	add	iy,de
	pop	bc
	djnz	.track
	ret
.play:	jp	(hl)

; Plays sample A, each on a channel of its own but for the last three, which share one with an earlier one
drum:	ld	a,b
sample:	ld	l,a
	ld	h,0
	add	hl,hl
	add	hl,hl
	add	hl,hl
	ld	de,samples
	add	hl,de
	ld	b,(hl)				; the channel
	inc	hl
	ld	c,1
	ld	a,b
	inc	a
.bit:	dec	a
	jr	z,.stop
	sla	c
	jr	.bit
.stop:	ld	a,c
	or	$80
	ld	e,a
	ld	d,0
	call	ym_b
	ld	a,$10				; the start, low and high, then the end
	call	.write
	ld	a,$18
	call	.write
	ld	a,$20
	call	.write
	ld	a,$28
	call	.write
	ld	a,$08				; the sides and the volume
	call	.write
	ld	e,c
	ld	d,0
	jp	ym_b
.write:	add	a,b
	ld	d,a
	ld	e,(hl)
	inc	hl
	jp	ym_b

; Plays note C, $10 * octave + 0 (C) to 11 (B), on the SSG's channel B: its period, halved for each octave
ssg_note:	ld	a,c
	and	15
	add	a,a
	ld	e,a
	ld	d,0
	ld	hl,periods
	add	hl,de
	ld	e,(hl)
	inc	hl
	ld	d,(hl)
	ld	a,c
	and	$70
	rrca
	rrca
	rrca
	rrca
.octave:	dec	a
	jr	z,.set
	srl	d
	rr	e
	jr	.octave
.set:	ld	c,d
	ld	d,b
	sla	d				; registers 0 and 1 are A's, 2 and 3 B's
	call	ym_a
	inc	d
	ld	e,c
	call	ym_a
	ld	hl,volumes
	ld	e,b
	ld	d,0
	add	hl,de
	ld	a,11<<1
	bit	0,b
	jr	z,.loud
	ld	a,8<<1				; the echo
.loud:	ld	(hl),a
	ret

; Each tick the SSG's notes lose half a step of volume
fade:	ld	b,0
.next:	ld	hl,volumes
	ld	e,b
	ld	d,0
	add	hl,de
	ld	a,(hl)
	or	a
	jr	z,.write
	dec	(hl)
	ld	a,(playing)
	or	a
	jr	nz,.on
	ld	(hl),0
.on:	ld	a,(hl)
.write:	srl	a
	ld	e,a
	ld	a,b
	add	a,8
	ld	d,a
	call	ym_a
	inc	b
	bit	1,b
	jr	z,.next
	ret

; Plays note C on FM channel B, 0-3
note:	ld	hl,keys
	call	of_b
	ld	d,$28
	ld	e,a				; key off, with no operator's bit
	call	ym_a
	ld	a,c
	and	15
	add	a,a
	ld	e,a
	ld	d,0
	ld	hl,pitches
	add	hl,de
	ld	e,(hl)
	inc	hl
	ld	d,(hl)				; DE: its F-number
	push	de
	ld	a,c				; the octave goes in bits 3-5 over its high bits
	and	$70
	rrca
	or	d
	ld	e,a
	ld	d,$A4				; which waits for the low byte
	call	channel
	pop	de
	ld	d,$A0
	call	channel
	ld	hl,keys
	call	of_b
	or	$F0				; the four operators
	ld	e,a
	ld	d,$28
	jp	ym_a

; Writes E to register D of channel B: two channels are in each half, at + 1 and + 2
channel:	bit	1,b
	jr	nz,.second
	ld	a,b
	inc	a
	add	a,d
	ld	d,a
	jp	ym_a
.second:	ld	a,b
	dec	a
	add	a,d
	ld	d,a
	jp	ym_b

; Gives channel B the instrument at HL: registers $30-$9C, four operators each, then $B0 and $B4
instrument:
	ld	c,$30
.reg:	ld	d,c
	ld	e,(hl)
	inc	hl
	call	channel
	ld	a,c
	add	a,4
	ld	c,a
	cp	$A0
	jr	nz,.reg
	ld	d,$B0
	ld	e,(hl)
	inc	hl
	call	channel
	ld	d,$B4
	ld	e,(hl)
	jp	channel

; A = the byte B of the table at HL
of_b:	push	de
	ld	e,b
	ld	d,0
	add	hl,de
	ld	a,(hl)
	pop	de
	ret

; Writes E to the YM2610's register D: ym_a its first half (FM 1 and 2, the SSG, ADPCM-B, the timers), ym_b
; its second (FM 3 and 4, ADPCM-A). The chip needs 17 of its clocks, 9 of the Z80's, between the number and
; the value, and 83, 42 of the Z80's, before another number: the return and the next call take longer.
ym_a:	ld	a,d
	out	(YM),a
	ld	a,e
	out	(YM+1),a
	ret
ym_b:	ld	a,d
	out	(YM+2),a
	ld	a,e
	out	(YM+3),a
	ret

; Writes a list at HL to the first half: registers and values, up to an $FF
ym_list:	ld	d,(hl)
	inc	hl
	ld	a,d
	inc	a
	ret	z
	ld	e,(hl)
	inc	hl
	call	ym_a
	jr	ym_list

keys:	.db	1,2,5,6				; the channels' numbers in register $28

; The F-numbers of an octave: frequency * 2^17 / 55556 for octave 4 (A is 440 Hz)
pitches:	.dw	617,654,693,734,778,824,873,925,980,1038,1100,1165
; The periods of octave 1: 125000 / frequency
periods:	.dw	3822,3608,3405,3214,3034,2863,2703,2551,2408,2273,2145,2025

silence:	.db	$28,$01, $28,$02, $28,$05, $28,$06	; the FM's keys off
	.db	$07,$3C, $08,0, $09,0, $0A,0	; the SSG: two tones
	.db	$10,$01, $10,$00, $FF		; ADPCM-B

	.include	"samples.inc"

; The samples' places come from the program's source, over 256: that is how the chip takes them. Each has
; its channel, its start and end, its sides and volume, and two bytes that make eight of it
	.macro	placed channel, start, size, sides
	.db	\channel, (\start>>8)&$FF, \start>>16, ((\start+\size-1)>>8)&$FF, (\start+\size-1)>>16, \sides, 0, 0
	.endm

samples:	placed	0, kick_sample, KICK_SIZE, $DC
	placed	1, snare_sample, SNARE_SIZE, $D8
	placed	2, hat_sample, HAT_SIZE, $CE
	placed	3, boom_sample, BOOM_SIZE, $DF
	placed	4, place_sample, PLACE_SIZE, $DA
	placed	5, pickup_sample, PICKUP_SIZE, $D8
	placed	5, death_sample, DEATH_SIZE, $DC
	placed	4, thud_sample, THUD_SIZE, $DC

; The instruments of the four FM channels: detune and multiple, level, attack, decay, sustain, release, the
; SSG's envelope, then feedback and algorithm, and the sides
instruments:	.dw	bass,soft,soft,lead
bass:	.db	$01,$00,$01,$01, $1A,$24,$1E,$05, $1F,$1F,$1F,$1F, $0E,$0C,$0B,$09, $02,$02,$02,$02, $37,$37,$37,$27, 0,0,0,0
	.db	$32,$C0
soft:	.db	$71,$02,$32,$01, $28,$30,$1A,$14, $12,$14,$12,$10, $06,$05,$06,$04, $01,$01,$01,$01, $25,$25,$25,$25, 0,0,0,0
	.db	$1C,$C0
lead:	.db	$01,$02,$01,$01, $1E,$2A,$0E,$0C, $1F,$1F,$1A,$1A, $08,$0A,$07,$06, $02,$02,$02,$02, $25,$25,$26,$26, 0,0,0,0
	.db	$2C,$C0

; The songs, both in E minor: each track's data, what plays its notes, and on which channel. A track is pairs of
; bytes, a note (0 a rest) and how many steps it lasts, and starts over at an $FF
battle_tracks:	.dw	battle_bass,note
	.db	0
	.dw	battle_low,note
	.db	1
	.dw	battle_high,note
	.db	2
	.dw	battle_lead,note
	.db	3
	.dw	battle_arp,ssg_note
	.db	0
	.dw	battle_echo,ssg_note
	.db	1
	.dw	battle_kick,drum
	.db	0
	.dw	battle_snare,drum
	.db	1
	.dw	battle_hat,drum
	.db	2

title_tracks:	.dw	title_bass,note
	.db	0
	.dw	battle_low,note
	.db	1
	.dw	battle_high,note
	.db	2
	.dw	title_lead,note
	.db	3
	.dw	battle_arp,ssg_note
	.db	0
	.dw	battle_echo,ssg_note
	.db	1
	.dw	title_kick,drum
	.db	0
	.dw	title_snare,drum
	.db	1
	.dw	title_hat,drum
	.db	2

; A bar of the bass from its root
	.macro	bar root
	.db	\root,2, \root,1, \root+$10,1, \root,2, \root,1, \root+$10,1, \root,2, \root+$10,2, \root,2, \root+$10,2
	.endm
battle_bass:
	bar	$24
	bar	$24
	bar	$20
	bar	$22
	bar	$24
	bar	$27
	bar	$20
	.db	$1B,2,$1B,1,$2B,1,$1B,2,$1B,1,$2B,1, $2B,2,$2B,2,$27,1,$26,1,$24,1,$22,1
	.db	$FF
title_bass:
	.db	$24,16, $24,16, $20,16, $22,16, $24,16, $27,16, $20,16, $1B,16, $FF

battle_low:
	.db	$37,16, $37,16, $37,16, $39,16, $37,16, $37,16, $37,16, $36,16, $FF
battle_high:
	.db	$3B,16, $3B,16, $40,16, $42,16, $3B,16, $42,16, $40,16, $3B,16, $FF

battle_lead:
	.db	$54,3,$52,1,$4B,2,$54,2, $57,4,$56,2,$52,2
	.db	$54,6,$4B,2, $49,2,$4B,2,$52,4
	.db	$54,3,$52,1,$4B,2,$54,2, $57,4,$59,2,$57,2
	.db	$56,6,$52,2, $4B,2,$52,2,$56,4
	.db	$5B,3,$59,1,$57,2,$54,2, $57,4,$54,2,$52,2
	.db	$57,3,$56,1,$52,2,$4B,2, $52,8
	.db	$54,2,$57,2,$54,2,$50,2, $4B,2,$50,2,$54,4
	.db	$53,4,$56,4, $5B,6,0,2
	.db	$FF
title_lead:
	.db	0,16, $4B,4,$52,4,$54,8, $57,8,$54,8, $56,12,$52,4
	.db	$54,16, $52,8,$4B,8, $50,8,$54,8, $53,8,0,8, $FF

; The chords' notes, one a step, four times each; the echo is the same three steps later
	.macro	chord first, second, third, fourth
	.rept	4
	.db	\first,1,\second,1,\third,1,\fourth,1
	.endr
	.endm
battle_arp:
	chord	$44,$47,$4B,$54
	chord	$44,$47,$4B,$54
	chord	$40,$44,$47,$50
	chord	$42,$46,$49,$52
	chord	$44,$47,$4B,$54
	chord	$47,$4B,$52,$57
	chord	$40,$44,$47,$50
	chord	$3B,$43,$46,$4B
	.db	$FF
battle_echo:
	.db	0,1,0,1,0,1
	chord	$54,$57,$5B,$64
	chord	$54,$57,$5B,$64
	chord	$50,$54,$57,$60
	chord	$52,$56,$59,$62
	chord	$54,$57,$5B,$64
	chord	$57,$5B,$62,$67
	chord	$50,$54,$57,$60
	.rept	3
	.db	$4B,1,$53,1,$56,1,$5B,1
	.endr
	.db	$4B,1,$FF

battle_kick:
	.rept	3
	.db	1,4,1,4,1,4,1,2,1,2
	.endr
	.db	1,4,1,4,1,3,1,3,1,2, $FF
battle_snare:
	.rept	3
	.db	0,4,1,8,1,4
	.endr
	.db	0,4,1,6,1,2,1,2,1,1,1,1, $FF
battle_hat:
	.db	1,1,1,1,1,2,1,2,1,2, $FF
title_kick:
	.db	1,8,1,8, 1,8,1,6,1,2, $FF
title_snare:
	.db	0,8,1,8, $FF
title_hat:
	.db	0,2,1,2, $FF
