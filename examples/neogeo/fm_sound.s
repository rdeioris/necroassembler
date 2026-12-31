; The sound program of fm.s: the YM2610's four FM channels play chords and a tune.

	.include	"sound.inc"

step	equ	ram			; 0-63
patch	equ	ram+1			; the instrument of the tune

; Timer B counts (256 - n) * 16 samples of 18 us: 208 of them are 60 ms, half a step
TEMPO	equ	48

irq:	reti				; not used: the main loop watches the timer's flag

main:	ld	b,0				; channels 0-2, the chords, have the soft instrument
.set:	ld	hl,soft
	call	instrument
	inc	b
	ld	a,b
	cp	3
	jr	nz,.set
	ld	hl,bell
	call	instrument
	ld	de,$26<<8 | TEMPO
	call	ym_a
	ld	de,$27<<8 | $2A			; load B, enable its flag and clear it
	call	ym_a

.next:	call	play
	ld	a,(step)
	and	7
	inc	a
	out	(REPLY),a			; the 68000 shows it
	call	half
	call	half
	ld	hl,step
	inc	(hl)
	res	6,(hl)
	jr	.next

; Waits for the timer; a command of the 68000's changes the tune's instrument
half:	ld	a,(command)
	or	a
	jr	z,.flag
	ld	c,a
	xor	a
	ld	(command),a
	ld	a,c
	cp	$10				; the lower ones are the system's
	jr	c,.flag
	ld	a,(patch)
	xor	1
	ld	(patch),a
	ld	hl,bell
	jr	z,.new
	ld	hl,brass
.new:	ld	b,3
	call	instrument
.flag:	in	a,(YM)			; the status: bit 1 is timer B's
	and	2
	jr	z,half
	ld	de,$27<<8 | $2A
	jp	ym_a

; A step: a chord on each eighth, and the tune
play:	ld	a,(step)
	rrca
	rrca
	rrca
	and	7				; the chord: one for 8 steps
	ld	e,a
	add	a,a
	add	a,e
	ld	e,a
	ld	d,0
	ld	hl,chords
	add	hl,de
	ld	a,(step)
	and	7
	jr	nz,.tune
	ld	b,0
.chord:	ld	c,(hl)
	inc	hl
	push	hl
	call	note
	pop	hl
	inc	b
	ld	a,b
	cp	3
	jr	nz,.chord
.tune:	ld	a,(step)
	ld	e,a
	ld	d,0
	ld	hl,tune
	add	hl,de
	ld	a,(hl)
	or	a
	ret	z
	ld	c,a
	ld	b,3
	jp	note

	.include	"fm.inc"

; The instruments, by register: detune and multiple, level, attack, decay, sustain rate, sustain level and
; release, SSG envelope; operators 1, 3, 2, 4. Then algorithm and feedback, and both sides on.
soft:	.db	$71,$02,$32,$01, $2A,$30,$12,$0A, $12,$14,$12,$10, $06,$05,$06,$04, $01,$01,$01,$01, $25,$25,$25,$25, 0,0,0,0
	.db	$1C,$C0
bell:	.db	$01,$07,$02,$01, $24,$2C,$0C,$08, $1F,$1F,$1F,$1F, $0A,$0C,$0A,$09, $04,$04,$04,$04, $36,$36,$26,$26, 0,0,0,0
	.db	$04,$C0
brass:	.db	$01,$01,$01,$01, $1A,$22,$20,$06, $14,$12,$13,$12, $06,$06,$06,$04, $00,$00,$00,$00, $17,$17,$17,$17, 0,0,0,0
	.db	$3A,$C0

chords:	.db	$39,$40,$44, $35,$39,$40, $40,$44,$47, $37,$3B,$42	; A minor, F, C, G
	.db	$39,$40,$44, $35,$39,$40, $37,$3B,$42, $39,$40,$44	; A minor, F, G, A minor
tune:	.db	$54,0,$50,0, $54,$55,$54,0, $50,0,$49,0, $50,0,$52,0
	.db	$54,0,$57,0, $54,0,$50,$52, $52,0,0,$50, $4B,0,$47,0
	.db	$49,0,$50,0, $54,0,$59,0, $57,0,$55,$54, $55,0,$50,0
	.db	$52,0,$54,0, $52,0,$4B,0, $49,0,0,0, 0,0,0,0
