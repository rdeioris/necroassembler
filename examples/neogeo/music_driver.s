; The sound driver of music.s: it plays a song of eight tracks on the timer's interrupt, and a sound effect
; over it. Commands: $10 plays the song from its start, $11 stops it, $12 the effect.
;
; A track is pairs of bytes, a note (0 a rest) and how many steps it lasts, and starts over at an $FF.

	.include	"sound.inc"

playing	equ	ram
ticks	equ	ram+1			; to the next step
beat	equ	ram+2			; 0-15, for the 68000
effect	equ	ram+3			; ticks the effect has left
volumes	equ	ram+4			; the SSG's channels A and B
state	equ	ram+8			; each track's place in its data, and the steps its note has left

; Timer B counts (256 - n) * 16 samples of 18 us: 52 of them are 15 ms, a tick
TICK	equ	204
STEP	equ	8				; ticks: 120 ms, 125 beats a minute
TRACKS	equ	8

irq:	push	af
	push	bc
	push	de
	push	hl
	push	ix
	push	iy
	ld	de,$27<<8 | $2A			; the flag down, and on with the interrupts
	call	ym_a
	call	fade
	call	effect_tick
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

main:	ld	hl,setup
	call	ym_list
	ld	hl,drum_setup
.drums:	ld	d,(hl)				; as ym_list, for the second half
	inc	hl
	ld	a,d
	inc	a
	jr	z,.voices
	ld	e,(hl)
	inc	hl
	call	ym_b
	jr	.drums
.voices:	ld	hl,bass
	ld	b,0
	call	instrument
	ld	hl,soft
	inc	b
	call	instrument
	ld	hl,soft
	inc	b
	call	instrument
	ld	hl,bell
	inc	b
	call	instrument
	ld	de,$26<<8 | TICK
	call	ym_a
	ld	de,$27<<8 | $2A
	call	ym_a
	ei

; The commands. The interrupt also writes to the chip: not while this does
.loop:	ld	hl,command
	ld	a,(hl)
	or	a
	jr	z,.loop
	ld	(hl),0
	di
	cp	$10
	call	z,begin_song
	cp	$11
	call	z,stop
	cp	$12
	call	z,begin_effect
	ei
	jr	.loop

begin_song:
	ld	hl,state
	ld	ix,tracks
	ld	b,TRACKS
.track:	ld	c,(ix+0)
	ld	(hl),c
	inc	hl
	ld	c,(ix+1)
	ld	(hl),c
	inc	hl
	ld	(hl),1				; its first note comes with the first step
	inc	hl
	ld	de,5
	add	ix,de
	djnz	.track
	ld	a,1
	ld	(ticks),a
	ld	(playing),a
	ld	a,15
	ld	(beat),a
	xor	a
	ret

stop:	xor	a
	ld	(playing),a
	out	(REPLY),a
	ld	hl,silence
	call	ym_list
	ld	de,$00<<8 | $BF			; the drums too
	call	ym_b
	xor	a
	ret

tick:	ld	hl,ticks
	dec	(hl)
	ret	nz
	ld	(hl),STEP
	ld	a,(beat)
	inc	a
	and	15
	ld	(beat),a
	inc	a
	out	(REPLY),a
	ld	ix,state
	ld	iy,tracks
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
	ld	de,5
	add	iy,de
	pop	bc
	djnz	.track
	ret
.play:	jp	(hl)

; Plays note C on the SSG's channel B: its period, halved for each octave, and its volume at the top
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
	ld	(hl),12<<1
	ret

; Each tick the SSG's notes lose half a step of volume, down to a quarter of it
fade:	ld	b,0
.next:	ld	hl,volumes
	ld	e,b
	ld	d,0
	add	hl,de
	ld	a,(hl)
	or	a
	jr	z,.done
	cp	4<<1
	jr	c,.keep
	dec	(hl)
.keep:	srl	a
	ld	e,a
	ld	a,(playing)
	or	a
	jr	nz,.write
	ld	(hl),0
	ld	e,0
.write:	ld	a,b
	add	a,8
	ld	d,a
	call	ym_a
.done:	inc	b
	bit	1,b
	jr	z,.next
	ret

; Drum B: its place and volume are set from the start, so its bit is enough
drum:	ld	e,1
	inc	b
.shift:	dec	b
	jr	z,.key
	sla	e
	jr	.shift
.key:	ld	d,0
	jp	ym_b

; The effect, on the SSG's channel C: a rising tone
begin_effect:
	ld	a,24
	ld	(effect),a
	xor	a
	ret
effect_tick:
	ld	hl,effect
	ld	a,(hl)
	or	a
	ret	z
	dec	(hl)
	ld	c,(hl)
	ld	a,c
	add	a,a
	add	a,a
	add	a,a
	add	a,40				; the period, from 224 down to 40
	ld	e,a
	ld	d,4
	call	ym_a
	ld	d,10
	ld	a,c
	or	a
	jr	z,.last
	ld	a,12
.last:	ld	e,a
	jp	ym_a

	.include	"fm.inc"

setup:	.db	$07,$38				; the SSG: three tones, no noise
	.db	$05,0, $FF
silence:	.db	$28,$01, $28,$02, $28,$05, $28,$06, $08,0, $09,0, $FF
drum_setup:
	.db	$01,$3F				; ADPCM-A's master volume
	.db	$10,KICK & $FF, $18,KICK >> 8, $20,KICK_END & $FF, $28,KICK_END >> 8, $08,$DD
	.db	$11,SNARE & $FF, $19,SNARE >> 8, $21,SNARE_END & $FF, $29,SNARE_END >> 8, $09,$D9
	.db	$12,HAT & $FF, $1A,HAT >> 8, $22,HAT_END & $FF, $2A,HAT_END >> 8, $0A,$90
	.db	$FF

; The periods of octave 1: 125000 / frequency
periods:	.dw	3822,3608,3405,3214,3034,2863,2703,2551,2408,2273,2145,2025

; The tracks: the data, what plays its notes, and on which channel
tracks:	.dw	bass_line,note
	.db	0
	.dw	low_voice,note
	.db	1
	.dw	high_voice,note
	.db	2
	.dw	melody,note
	.db	3
	.dw	arpeggio,ssg_note
	.db	0
	.dw	kicks,drum
	.db	0
	.dw	snares,drum
	.db	1
	.dw	hats,drum
	.db	2

; The instruments, as fm_sound.s's
bass:	.db	$01,$00,$01,$01, $1C,$26,$20,$06, $1F,$1F,$1F,$1F, $0C,$0A,$0A,$08, $02,$02,$02,$02, $37,$37,$37,$27, 0,0,0,0
	.db	$2A,$C0
soft:	.db	$71,$02,$32,$01, $2A,$30,$1A,$12, $12,$14,$12,$10, $06,$05,$06,$04, $01,$01,$01,$01, $25,$25,$25,$25, 0,0,0,0
	.db	$1C,$C0
bell:	.db	$01,$07,$02,$01, $24,$2C,$10,$0A, $1F,$1F,$1F,$1F, $0A,$0C,$0A,$09, $04,$04,$04,$04, $36,$36,$26,$26, 0,0,0,0
	.db	$04,$C0

; The song: four bars of sixteen steps
bass_line:
	.db	$29,2,$29,2,$39,2,$29,2, $29,2,$34,2,$37,2,$39,2
	.db	$25,2,$25,2,$35,2,$25,2, $25,2,$30,2,$33,2,$35,2
	.db	$30,2,$30,2,$40,2,$30,2, $30,2,$37,2,$3B,2,$40,2
	.db	$27,2,$27,2,$37,2,$27,2, $27,2,$32,2,$35,2,$37,2, $FF
low_voice:
	.db	$40,16, $39,16, $40,16, $3B,16, $FF
high_voice:
	.db	$44,16, $40,16, $44,16, $42,16, $FF
melody:	.db	$54,3,$52,1,$50,4,$49,2,$50,2,$52,4
	.db	$50,3,$49,1,$45,4,$49,2,$50,2,$55,4
	.db	$54,3,$52,1,$50,4,$54,2,$57,2,$60,4
	.db	$5B,3,$57,1,$52,4,$54,2,$52,2,$4B,4, $FF
arpeggio:
	.rept	4
	.db	$49,1,$50,1,$54,1,$59,1
	.endr
	.rept	4
	.db	$45,1,$49,1,$50,1,$55,1
	.endr
	.rept	4
	.db	$50,1,$54,1,$57,1,$60,1
	.endr
	.rept	4
	.db	$47,1,$4B,1,$52,1,$57,1
	.endr
	.db	$FF
kicks:	.db	1,6,1,2,1,8, $FF
snares:	.db	0,4,1,8,1,4, 0,4,1,8,1,3,1,1, $FF
hats:	.db	1,2, $FF
