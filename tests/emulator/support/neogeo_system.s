* The Neo Geo's system ROM as necroassembler's debugger has it: written for this project from the NeoGeo
* Development Wiki's descriptions of the calls, with nothing of SNK's in it. One ROM serves the AES and the
* MVS: REG_STATUS_B says which it is on.
*
* It sets the hardware up, starts the cartridge's USER and answers its calls. Left out: the boot animation,
* the service and soft DIP menus, HOW_TO_PLAY's and CARD_ERROR's screens, the bookkeeping, and the saving of a game's data in backup RAM.
*
* What no document says is marked ESTIMATE.
*
* crates/necro-vm/tests/neogeo_system.rs builds it and compares it with neogeo/system/system.bin; it says
* how to write that file again.

SYSROM_AT	equ	$C00000
STACK		equ	$10F300
RAMBYTES	equ	$10000
PLAYER_MOD	equ	$10FDB6			0 never played, 1 playing, 2 continue, 3 game over
FRAME_TIMER	equ	$10FDDB			frames left of the compulsion timer's second
INT1_SKIP	equ	$10FEE3			SYSTEM_INT1 skips MESS_OUT and SYSTEM_IO
MESS_BUFFER	equ	$10FF00
COINS		equ	$10FE90			ours: the coin inputs of the last SYSTEM_IO
CREDITS		equ	$D00034			BCD, player 1's then player 2's
COINAGE		equ	$D0003A			coins for a credit, credits a coin: player 1's, 2's
BACKUP_TEXT	equ	$D00010

* The cartridge's header
GAME_SETTINGS	equ	$116			the settings' lists: Japan's, the US's, Europe's
EYECATCHER	equ	$114			1: the game shows its own boot animation
USER		equ	$122
PLAYER_START	equ	$128
COIN_SOUND	equ	$134

	.logical SYSROM_AT

* The vectors: the cartridge's take over once REG_SWPROM is written.
	dc.l	STACK,start
	dcb.l	23,fault
	dc.l	system_int1,system_int2,reset_int
	dcb.l	4,fault

	dcb.b	SYSROM_AT+$400-*,$FF
	dc.b	0				the system's type and its country: the loader's to fill in
	dc.b	0

start	bra.w	power_on

* The calls, each a jump
	dcb.b	SYSROM_AT+$438-*,$FF
	jmp	system_int1
	jmp	system_int2
	jmp	system_return
	jmp	system_io
	jmp	credit_check
	jmp	credit_down
	jmp	read_calendar
	jmp	setup_calendar
	jmp	card
	jmp	card_error
	jmp	how_to_play
	dcb.b	SYSROM_AT+$4C2-*,$FF
	jmp	fix_clear
	jmp	lsp_1st
	jmp	mess_out
	jmp	controller_setup

* An exception nothing handles: the watchdog resets the machine.
fault	bra.s	fault

power_on
	move.w	#$2700,sr
	lea	STACK,sp
	move.b	d0,REG_DIPSW
	move.w	#7,REG_IRQACK
	clr.w	REG_LSPCMODE

	lea	RAMSTART,a0
	move.w	#RAMBYTES/4-1,d1
	moveq	#0,d0
.ram	move.l	d0,(a0)+
	dbra	d1,.ram

	move.b	d0,REG_NOSHADOW
	move.b	d0,REG_SRAMLOCK
	move.b	d0,REG_CRDNORMAL
	move.b	d0,REG_CRDLOCK1
	move.b	d0,REG_CRDLOCK2
	move.b	d0,REG_PALBANK1
	bsr.w	black
	move.b	d0,REG_PALBANK0
	bsr.w	black

	move.w	#1,REG_VRAMMOD
	moveq	#0,d0				VRAM: the slow part
	move.w	#$7FFF,d1
	bsr.w	fill
	move.w	#$8000,d0			and the fast one
	move.w	#$7FF,d1
	bsr.w	fill
	bsr.w	lsp_1st
	bsr.w	fix_clear

	move.b	REG_STATUS_B,d0
	and.b	#$80,d0
	move.b	d0,BIOS_MVS_FLAG
	move.b	SYSROM_AT+$401,BIOS_COUNTRY_CODE
	move.l	#MESS_BUFFER,BIOS_MESS_POINT
	bsr.w	controller_setup
	bsr.w	game_settings

	tst.b	BIOS_MVS_FLAG
	beq.s	.home
	bsr.w	backup_setup
	bsr.w	sound_handover
	move.b	d0,REG_RESETCL1			the lockouts off: coins are taken
	move.b	d0,REG_RESETCL2
.home	move.b	d0,REG_CRTFIX
	move.b	d0,REG_SWPROM
	tst.b	BIOS_MVS_FLAG
	beq.s	.init
	move.b	#3,REG_SOUND			the cartridge's sound program starts over
.init	moveq	#0,d0

* Starts USER with the request in d0. ESTIMATE: BIOS_SYSTEM_MODE gives the game the vertical blank from
* the first request on.
request	move.w	#$2700,sr
	lea	STACK,sp
	move.b	d0,REG_DIPSW
	move.b	d0,BIOS_USER_REQUEST
	cmp.b	#3,d0
	bne.s	.go
	move.b	#$30,BIOS_COMPULSION_TIMER	30 seconds for a start button
	move.b	#59,FRAME_TIMER
.go	move.b	#$80,BIOS_SYSTEM_MODE
	jmp	USER

* SYSTEM_RETURN: USER is done. After the first request comes the boot animation, if the game has one and
* this is the console; then the title when there are credits (unless the game's title mode says it was
* there), and else the demo.
system_return
	move.w	#$2700,sr
	move.w	#7,REG_IRQACK
	clr.b	BIOS_SYSTEM_MODE
	tst.b	BIOS_MVS_FLAG
	bne.s	.arcade
	tst.b	BIOS_USER_REQUEST
	bne.s	.demo
	cmp.b	#1,EYECATCHER
	bne.s	.demo
	moveq	#1,d0
	bra.s	request
.arcade	tst.w	CREDITS
	beq.s	.demo
	tst.b	BIOS_TITLE_MODE
	bne.s	.demo
	moveq	#3,d0
	bra.s	request
.demo	moveq	#2,d0
	bra.s	request

* The game's settings at their defaults, from the header's list for the region: a name of 16 bytes, two times
* and two counts as they are, and ten bytes with the default choice in the upper half and how many there are
* in the lower. ESTIMATE: the game finds them in that order, each choice as its number.
game_settings
	moveq	#0,d0
	move.b	BIOS_COUNTRY_CODE,d0
	add.w	d0,d0
	add.w	d0,d0
	lea	GAME_SETTINGS.w,a0
	move.l	(a0,d0.w),d0
	beq.s	.done
	cmp.l	#$100000-32,d0
	bhi.s	.done				no list in the ROM's first megabyte
	move.l	d0,a0
	lea	16(a0),a0
	lea	BIOS_GAME_DIP,a1
	moveq	#6-1,d1
.special move.b	(a0)+,(a1)+
	dbra	d1,.special
	moveq	#10-1,d1
.simple	move.b	(a0)+,d0
	lsr.b	#4,d0
	move.b	d0,(a1)+
	dbra	d1,.simple
.done	rts

* The palette bank selected goes black: SNK's black has the dark bit.
black	lea	PALETTES,a0
	move.w	#$1000/2-1,d1
	move.l	#$80008000,d0
.next	move.l	d0,(a0)+
	dbra	d1,.next
	move.b	d0,REG_DIPSW
	rts

* Clears d1 + 1 words of VRAM from d0.
fill	move.w	d0,REG_VRAMADDR
	lea	REG_VRAMRW,a0
	moveq	#0,d0
.next	move.w	d0,(a0)
	move.b	d0,REG_DIPSW
	dbra	d1,.next
	rts

* The first start of the board's backup RAM.
backup_setup
	lea	BACKUP_TEXT,a0
	lea	backup_ok(pc),a1
	moveq	#4-1,d1
.look	cmpm.l	(a0)+,(a1)+
	bne.s	.new
	dbra	d1,.look
	rts
.new	move.b	d0,REG_SRAMUNLOCK
	lea	BACKUPRAM,a0
	move.w	#$10000/4-1,d1
	moveq	#0,d0
.clear	move.l	d0,(a0)+
	move.b	d0,REG_DIPSW
	dbra	d1,.clear
	lea	BACKUP_TEXT,a0
	lea	backup_ok(pc),a1
	moveq	#4-1,d1
.text	move.l	(a1)+,(a0)+
	dbra	d1,.text
	move.l	#$01010101,COINAGE
	move.b	d0,REG_SRAMLOCK
	rts

backup_ok
	dc.b	"BACKUP RAM OK!",$80,0

* The Z80 runs the board's sound ROM: command 1 makes it wait in its RAM while the ROMs change places.
sound_handover
	moveq	#20-1,d2
.again	move.w	#4000,d1			some 5 ms: the sound program may still be starting
.pause	dbra	d1,.pause
	move.b	d0,REG_DIPSW
	move.b	#1,REG_SOUND
	move.w	#2000,d1
.reply	cmp.b	#1,REG_SOUND
	beq.s	.done
	dbra	d1,.reply
	dbra	d2,.again
.done	rts

* ---------------------------------------------------------------------------------------------------
* Interrupts

* SYSTEM_INT1: the vertical blank's, while the system has it.
system_int1
	movem.l	d0-d7/a0-a6,-(sp)
	move.w	#4,REG_IRQACK
	move.b	d0,REG_DIPSW
	tst.b	INT1_SKIP
	bne.s	.skip
	bsr.w	mess_out
	bsr.s	system_io
.skip	movem.l	(sp)+,d0-d7/a0-a6
	rte

* SYSTEM_INT2: the timer's.
system_int2
	move.w	#2,REG_IRQACK
	rte

reset_int
	move.w	#1,REG_IRQACK
	rte

* ---------------------------------------------------------------------------------------------------
* The inputs

* SYSTEM_IO: the pads and buttons to their variables; then the coins and the start buttons, which may
* call the game's COIN_SOUND and PLAYER_START, or start its title.
system_io
	addq.l	#1,BIOS_FRAME_COUNTER
	move.b	REG_P1CNT,d0
	lea	BIOS_P1STATUS,a1
	bsr.w	pad
	move.b	REG_P2CNT,d0
	lea	BIOS_P2STATUS,a1
	bsr.w	pad

	move.b	REG_STATUS_B,d0
	not.b	d0
	and.b	#$0F,d0
	move.b	BIOS_STATCURNT_RAW,d1
	not.b	d1
	and.b	d0,d1				d1: just pressed
	move.b	d0,BIOS_STATCURNT_RAW
	move.b	d1,BIOS_STATCHANGE_RAW
	tst.b	BIOS_MVS_FLAG
	beq.s	.select
	and.b	#$05,d0				the MVS's select buttons choose the slot
	and.b	#$05,d1
.select	move.b	d0,BIOS_STATCURNT
	move.b	d1,BIOS_STATCHANGE

	moveq	#0,d7				d7: a coin came in
	tst.b	BIOS_MVS_FLAG
	beq.s	.starts
	bsr.w	coins
.starts	bsr.w	starts
	tst.b	d7
	beq.s	.done
	cmp.b	#2,BIOS_USER_REQUEST		a coin in the demo: on to the title
	bne.s	.done
	cmp.b	#1,BIOS_USER_MODE
	bne.s	.done
	moveq	#3,d0
	bra.w	request
.done	rts

* A pad: its port's byte in d0, its variables at a1. A button held repeats after 16 frames, then every 8.
pad	not.b	d0
	move.b	2(a1),d1
	move.b	d1,1(a1)			the frame before
	move.b	d0,2(a1)
	not.b	d1
	and.b	d0,d1
	move.b	d1,3(a1)			just pressed
	move.b	d1,4(a1)
	beq.s	.held
	move.b	#16,5(a1)
	rts
.held	tst.b	d0
	beq.s	.done
	subq.b	#1,5(a1)
	bne.s	.done
	move.b	d0,4(a1)
	move.b	#8,5(a1)
.done	rts

* The coins. ESTIMATE: coin 1 and the service button are player 1's, coin 2 player 2's, a credit each.
coins	move.b	REG_STATUS_A,d0
	not.b	d0
	and.b	#$07,d0
	move.b	COINS,d1
	not.b	d1
	and.b	d0,d1
	move.b	d0,COINS
	move.b	d1,d7
	beq.s	.none
	move.b	d0,REG_SRAMUNLOCK
	move.b	d7,d0
	and.b	#$05,d0
	beq.s	.second
	lea	CREDITS,a0
	bsr.s	.credit
.second	btst	#1,d7
	beq.s	.sound
	lea	CREDITS+1,a0
	bsr.s	.credit
.sound	move.b	d0,REG_SRAMLOCK
	tst.w	COIN_SOUND
	beq.s	.none
	move.w	d7,-(sp)
	jsr	COIN_SOUND
	move.w	(sp)+,d7
.none	rts
.credit	move.b	(a0),d0
	moveq	#1,d1
	and.b	#$EF,ccr
	abcd	d1,d0
	bcc.s	.keep
	move.b	#$99,d0
.keep	move.b	d0,(a0)
	rts

* The start buttons: PLAYER_START for each player not in the game who has a credit (the AES asks for
* none). It leaves BIOS_START_FLAG's bit when the player starts, and the credit goes.
starts	moveq	#0,d2				d2: the players asking
	btst	#0,BIOS_STATCHANGE
	beq.s	.two
	moveq	#1,d2
.two	btst	#2,BIOS_STATCHANGE
	beq.s	.who
	addq.b	#2,d2
.who	tst.b	BIOS_MVS_FLAG
	beq.s	.modes
	bsr.w	compulsion
	tst.b	CREDITS
	bne.s	.pay2
	and.b	#$FE,d2
.pay2	tst.b	CREDITS+1
	bne.s	.modes
	and.b	#$FD,d2
.modes	cmp.b	#1,PLAYER_MOD
	bne.s	.mod2
	and.b	#$FE,d2
.mod2	cmp.b	#1,PLAYER_MOD+1
	bne.s	.ask
	and.b	#$FD,d2
.ask	tst.b	d2
	beq.s	.none
	tst.w	PLAYER_START
	beq.s	.none
	move.b	d2,BIOS_START_FLAG
	move.b	d2,d0
	and.b	#1,d0
	move.b	d0,BIOS_CREDIT_DEC
	lsr.b	#1,d2
	move.b	d2,BIOS_CREDIT_DEC+1
	move.w	d7,-(sp)
	jsr	PLAYER_START
	move.w	(sp)+,d7
	btst	#0,BIOS_START_FLAG
	bne.s	.took1
	clr.b	BIOS_CREDIT_DEC
.took1	btst	#1,BIOS_START_FLAG
	bne.s	.took2
	clr.b	BIOS_CREDIT_DEC+1
.took2	bra.w	credit_down
.none	rts

* The title's countdown: at its end the players with a credit start.
compulsion
	cmp.b	#3,BIOS_USER_REQUEST
	bne.s	.no
	cmp.b	#1,BIOS_USER_MODE
	bne.s	.no
	tst.b	BIOS_COMPULSION_TIMER
	beq.s	.no
	subq.b	#1,FRAME_TIMER
	bpl.s	.no
	move.b	#59,FRAME_TIMER
	move.b	BIOS_COMPULSION_TIMER,d0
	moveq	#1,d1
	and.b	#$EF,ccr
	sbcd	d1,d0
	move.b	d0,BIOS_COMPULSION_TIMER
	bne.s	.no
	moveq	#3,d2
.no	rts

* CREDIT_CHECK: a player's BIOS_CREDIT_DEC goes to 0 when the credits are fewer.
credit_check
	tst.b	BIOS_MVS_FLAG
	beq.s	.done
	lea	CREDITS,a0
	lea	BIOS_CREDIT_DEC,a1
	moveq	#2-1,d1
.next	move.b	(a0)+,d0
	cmp.b	(a1)+,d0			BCD compares as it is
	bcc.s	.enough
	clr.b	-1(a1)
.enough	dbra	d1,.next
.done	rts

* CREDIT_DOWN: takes BIOS_CREDIT_DEC's credits.
credit_down
	tst.b	BIOS_MVS_FLAG
	beq.s	.done
	move.b	d0,REG_SRAMUNLOCK
	lea	CREDITS,a0
	lea	BIOS_CREDIT_DEC,a1
	moveq	#2-1,d2
.next	move.b	(a0),d0
	move.b	(a1)+,d1
	and.b	#$EF,ccr
	sbcd	d1,d0
	bcc.s	.keep
	moveq	#0,d0
.keep	move.b	d0,(a0)+
	dbra	d2,.next
	move.b	d0,REG_SRAMLOCK
.done	rts

* CONTROLLER_SETUP: the AES has a standard pad in each port, the MVS its own controls (0), or a mahjong
* panel when DIP switch 3 is on.
controller_setup
	moveq	#1,d0
	tst.b	BIOS_MVS_FLAG
	beq.s	.both
	moveq	#0,d0
	btst	#2,REG_DIPSW
	bne.s	.both
	move.b	#3,BIOS_P1STATUS
	move.b	d0,BIOS_P2STATUS
	rts
.both	move.b	d0,BIOS_P1STATUS
	move.b	d0,BIOS_P2STATUS
	rts

* ---------------------------------------------------------------------------------------------------
* The video

* FIX_CLEAR: tile $FF everywhere, but tile $20, which hides what is under it, in the first and the last
* column.
fix_clear
	move.w	#1,REG_VRAMMOD
	move.w	#FIXMAP,REG_VRAMADDR
	lea	REG_VRAMRW,a0
	moveq	#$20,d0
	bsr.s	.column
	move.w	#$FF,d0
	move.w	#38*32-1,d1
	bsr.s	.write
	moveq	#$20,d0
.column	moveq	#32-1,d1
.write	move.w	d0,(a0)
	nop
	dbra	d1,.write
	rts

* LSP_1ST: every sprite at full size, 0 tiles high and off the picture's right; sprite 0's tiles $FF.
lsp_1st	move.w	#1,REG_VRAMMOD
	lea	REG_VRAMRW,a0
	move.w	#SCB2,REG_VRAMADDR
	move.w	#$0FFF,d0
	bsr.s	.fill
	move.w	#SCB3,REG_VRAMADDR
	moveq	#0,d0
	bsr.s	.fill
	move.w	#SCB4,REG_VRAMADDR
	move.w	#$BE00,d0
	bsr.s	.fill
	move.w	#SCB1,REG_VRAMADDR
	moveq	#32-1,d1
	move.w	#$FF,d0
.tile	move.w	d0,(a0)
	nop
	nop
	clr.w	(a0)
	dbra	d1,.tile
	rts
.fill	move.w	#512-1,d1
.next	move.w	d0,(a0)
	nop
	dbra	d1,.next
	rts

* MESS_OUT: runs the lists in the buffer, up to BIOS_MESS_POINT, and empties it. An entry is a pointer to
* a list, or 0 and then the list itself. ESTIMATE: command 5 adds to the address that command 3 or 5 gave
* last, not to where the text ended.
*
*	a0 the buffer	a1 the list	a2 REG_VRAMRW	a3 the data's next byte
*	d3 the lists called	d4, d5 the data's format	d6 the VRAM address given last
mess_out
	btst	#0,BIOS_MESS_BUSY
	bne.w	.busy
	lea	MESS_BUFFER,a0
	lea	REG_VRAMRW,a2
	moveq	#0,d3
	moveq	#0,d4
	moveq	#0,d5
	moveq	#0,d6
.entry	cmp.l	BIOS_MESS_POINT,a0
	bcc.w	.end
	move.l	(a0)+,d0
	beq.s	.direct
	move.l	d0,a1
	bsr.s	run_list
	bra.s	.entry
.direct	move.l	a0,a1
	bsr.s	run_list
	move.l	a1,a0
	bra.s	.entry
.end	move.l	#MESS_BUFFER,BIOS_MESS_POINT
.busy	rts

* A list, to its command 0. Its lists called are on the stack, d3 of them.
run_list
	move.w	(a1)+,d0
	move.w	d0,d1
	lsr.w	#8,d1				d1: the command's upper byte
	and.w	#$FF,d0
	cmp.w	#13,d0
	bhi.s	run_list				nothing it knows
	add.w	d0,d0
	move.w	.table(pc,d0.w),d0
	jmp	.table(pc,d0.w)
.table	dc.w	.stop-.table,.format-.table,.step-.table,.address-.table
	dc.w	.data-.table,.add-.table,.resume-.table,.inline-.table
	dc.w	.tall-.table,.japan-.table,.call-.table,.return-.table
	dc.w	.repeat-.table,.count-.table

.stop	add.w	d3,d3				0: the end, out of the lists called too
	add.w	d3,d3
	add.w	d3,sp
	moveq	#0,d3
	rts

.format	move.w	d1,d5				1: how data is written
	move.w	(a1)+,d4
	bra.s	run_list

.step	move.w	d1,2(a2)			2: REG_VRAMMOD
	bra.s	run_list

.address
	move.w	(a1)+,d6			3: the VRAM address
	move.w	d6,-2(a2)
	bra.s	run_list

.data	move.l	(a1)+,a3			4: data
	bsr.w	put_data
	bra.s	run_list

.add	add.w	(a1)+,d6			5: on from the address
	move.w	d6,-2(a2)
	bra.s	run_list

.resume	bsr.w	put_data				6: more of the same data
	bra.s	run_list

.inline	move.l	a3,-(sp)			7: data in the list
	move.l	a1,a3
	bsr.w	put_data
	move.l	a3,d0
	addq.l	#1,d0
	and.b	#$FE,d0
	move.l	d0,a1
	move.l	(sp)+,a3
	bra.w	run_list

.tall	lsl.w	#8,d1				8: 8 x 16 letters
	moveq	#0,d2
	bra.s	.letters
.japan	lsl.w	#8,d1				9: the same with kana, from page 0
	and.w	#$F000,d1
	moveq	#1,d2
.letters
	move.w	#$20,2(a2)
	move.l	a1,d7
	bsr.s	half
	move.l	d7,a1				their lower halves are 64 tiles on
	add.w	#$40,d1
	move.w	d6,d0
	addq.w	#1,d0
	move.w	d0,-2(a2)
	bsr.s	half
	move.w	d6,-2(a2)
	move.l	a1,d0
	addq.l	#1,d0
	and.b	#$FE,d0
	move.l	d0,a1
	bra.w	run_list

.call	move.l	(a1)+,d0			A: another list
	move.l	a1,-(sp)
	addq.w	#1,d3
	move.l	d0,a1
	bra.w	run_list

.return	tst.w	d3				B: back from it
	beq.w	.stop
	subq.w	#1,d3
	move.l	(sp)+,a1
	bra.w	run_list

.repeat	move.w	(a1)+,d0			C: a word d1 times
	bra.s	.next1
.again1	move.w	d0,(a2)
	nop
.next1	dbra	d1,.again1
	bra.w	run_list

.count	move.w	(a1)+,d0			D: the same, its lower byte counting up
	bra.s	.next2
.again2	move.w	d0,(a2)
	addq.b	#1,d0
.next2	dbra	d1,.again2
	bra.w	run_list

* Letters from a1 to $FF, d1 added to each tile's number. ESTIMATE: how a letter past $5F gives its tile.
half	moveq	#0,d0
	move.b	(a1)+,d0
	cmp.b	#$FF,d0
	beq.s	.done
	cmp.b	#$20,d0
	bcs.s	.low
	cmp.b	#$60,d0
	bcs.s	.ascii
	tst.w	d2
	beq.s	.write
	cmp.b	#$80,d0
	bcc.s	.write
	add.w	#$40,d0				$60-$7F: tiles $A0-$BF
	bra.s	.write
.low	tst.w	d2
	beq.s	.write
	add.w	#$80,d0				0-$1F: tiles $80-$9F
	bra.s	.write
.ascii	sub.w	#$20,d0
.write	add.w	d1,d0
	move.w	d0,(a2)
	bra.s	half
.done	rts

* Data from a3, as command 1 said. d5's bit 1: words, not bytes; bit 0: d4 is how many, not the end's
* mark. A byte's upper half is d4's, whose lower half is then the count or the mark.
put_data
	btst	#1,d5
	bne.s	.words
	move.w	d4,d0
	btst	#0,d5
	bne.s	.bytes
.mark	move.b	(a3)+,d0
	cmp.b	d4,d0
	beq.s	.done
	move.w	d0,(a2)
	bra.s	.mark
.bytes	moveq	#0,d2
	move.b	d4,d2
	bra.s	.next1
.byte	move.b	(a3)+,d0
	move.w	d0,(a2)
.next1	dbra	d2,.byte
.done	rts
.words	btst	#0,d5
	bne.s	.size
.wmark	move.w	(a3)+,d0
	cmp.w	d4,d0
	beq.s	.done
	move.w	d0,(a2)
	bra.s	.wmark
.size	move.w	d4,d2
	bra.s	.next2
.word	move.w	(a3)+,(a2)
.next2	dbra	d2,.word
	rts

* ---------------------------------------------------------------------------------------------------
* The memory card, 2 KB in blocks of 64 bytes, as the wiki describes SNK's format: block 0 the header, 1 and 2
* the directory (32 entries of 4 bytes: the sub-number or $FF, the game's number, the first block), 3 and 4 the
* FAT and its copy (a byte a block: 0 free, 1 a chain's last, 2 the system's, or the next), then the data.
* ESTIMATE: a FAT's checksum is the sum of its 64 bytes, and the entries past the card's end are the system's.

CARD_BASE	equ	$800000
DIRECTORY	equ	64
FAT		equ	3*64
FAT2		equ	4*64
FIRST_BLOCK	equ	5
BLOCKS		equ	32

* CARD: BIOS_CARD_COMMAND's work, its answer in BIOS_CARD_ANSWER.
card	movem.l	d0-d7/a0-a6,-(sp)
	bsr.s	card_work
	move.b	d0,REG_CRDLOCK1
	move.b	d0,REG_CRDLOCK2
	move.b	d0,BIOS_CARD_ANSWER
	movem.l	(sp)+,d0-d7/a0-a6
	rts

* CARD_ERROR: a card that isn't formatted is, and the command runs again. ESTIMATE: SNK's asks first on the
* console, and shows what went wrong; this one has no screens.
card_error
	cmp.b	#$81,BIOS_CARD_ANSWER
	bne.s	.done
	move.b	BIOS_CARD_COMMAND,-(sp)
	clr.b	BIOS_CARD_COMMAND
	bsr.s	card
	move.b	(sp)+,BIOS_CARD_COMMAND
	tst.b	BIOS_CARD_ANSWER
	beq.s	card
.done	rts

* The answer in d0
card_work
	lea	CARD_BASE,a6
	move.b	REG_STATUS_B,d6
	moveq	#$30,d0
	and.b	d6,d0
	beq.s	.in
	move.b	#$80,d0				no card
	rts
.in	moveq	#0,d7
	move.b	BIOS_CARD_COMMAND,d7
	cmp.b	#7,d7
	bhi.w	card_missing			ESTIMATE
	move.w	#%01011001,d0			0, 3, 4 and 6 write
	btst	d7,d0
	beq.s	.reads
	btst	#6,d6
	beq.s	.writes
	move.b	#$85,d0
	rts
.writes	move.b	d0,REG_CRDUNLOCK1
	move.b	d0,REG_CRDUNLOCK2
	tst.b	d7
	beq.w	card_format
.reads	lea	card_magic(pc),a0
	move.w	#$20,d0
.magic	bsr.w	card_get
	cmp.b	(a0)+,d1
	bne.s	.blank
	addq.w	#2,d0
	cmp.w	#$30,d0
	bne.s	.magic
	bsr.w	card_check
	bne.s	.broken
	add.w	d7,d7
	move.w	card_jobs(pc,d7.w),d7
	move.w	BIOS_CARD_FCB,d5
	move.b	BIOS_CARD_SUB,d6
	move.l	BIOS_CARD_START,a1
	jmp	card_jobs(pc,d7.w)
.blank	move.b	#$81,d0
	rts
.broken	move.b	#$83,d0
	rts

card_jobs
	dc.w	card_format-card_jobs,card_search-card_jobs,card_load-card_jobs,card_save-card_jobs
	dc.w	card_delete-card_jobs,card_title-card_jobs,card_name_save-card_jobs,card_name_load-card_jobs
card_magic
	dc.b	"NEO-GEO",$80

* The card's byte d0: in d1.
card_get
	move.w	d0,-(sp)
	add.w	d0,d0
	move.w	(a6,d0.w),d1
	and.w	#$FF,d1
	move.w	(sp)+,d0
	rts
* d1 to the card's byte d0.
card_put
	move.w	d0,-(sp)
	add.w	d0,d0
	move.w	d1,(a6,d0.w)
	move.w	(sp)+,d0
	rts

* The sum of the FAT at d0, in d2.
card_sum
	moveq	#64-1,d3
	moveq	#0,d2
.next	bsr.s	card_get
	add.b	d1,d2
	addq.w	#1,d0
	dbra	d3,.next
	rts

* Not equal when both FATs are wrong; the copy is used instead of a wrong first one, and the other way round.
card_check
	move.w	#FAT,d0
	bsr.s	card_sum
	move.w	#$0D,d0
	bsr.s	card_get
	cmp.b	d1,d2
	beq.s	.second
	move.w	#FAT2,d0
	bsr.s	card_sum
	move.w	#$0E,d0
	bsr.s	card_get
	cmp.b	d1,d2
	bne.s	.done
	move.w	#FAT2,d0
	move.w	#FAT,d4
	bra.s	.repair
.second	move.w	#FAT2,d0
	bsr.s	card_sum
	move.w	#$0E,d0
	bsr.s	card_get
	cmp.b	d1,d2
	beq.s	.done
	move.w	#FAT,d0
	move.w	#FAT2,d4
.repair	move.b	d0,REG_CRDUNLOCK1
	move.b	d0,REG_CRDUNLOCK2
	bsr.s	card_copy
	cmp.w	d0,d0
.done	rts

* The FAT at d0 to the one at d4, and both checksums.
card_copy
	moveq	#64-1,d3
	moveq	#0,d2
.next	bsr.w	card_get
	add.b	d1,d2
	exg	d0,d4
	bsr.s	card_put
	exg	d0,d4
	addq.w	#1,d0
	addq.w	#1,d4
	dbra	d3,.next
	move.w	#$0D,d0
	move.b	d2,d1
	bsr.w	card_put
	addq.w	#1,d0
	bra.w	card_put

* The FAT has changed: its copy and the checksums. Answers 0.
card_done
	move.w	#FAT,d0
	move.w	#FAT2,d4
	bsr.s	card_copy
	moveq	#0,d0
	rts

* Command 0: a card with nothing on it.
card_format
	moveq	#0,d0
	moveq	#0,d1
.clear	bsr.w	card_put
	addq.w	#1,d0
	cmp.w	#BLOCKS*64,d0
	bne.s	.clear
	move.w	#$0A,d0
	moveq	#BLOCKS*128>>8,d1		the addresses the card takes
	bsr.w	card_put
	move.w	#$10,d0				the user's name
	moveq	#$20,d1
.name	bsr.w	card_put
	addq.w	#1,d0
	cmp.w	#$20,d0
	bne.s	.name
	lea	card_magic(pc),a0
.magic	move.b	(a0)+,d1
	bsr.w	card_put
	addq.w	#2,d0
	cmp.w	#$30,d0
	bne.s	.magic
	move.b	BIOS_COUNTRY_CODE,d1
	bsr.w	card_put
	move.w	#DIRECTORY,d0
	move.w	#$FF,d1
.free	bsr.w	card_put
	addq.w	#4,d0
	cmp.w	#FAT,d0
	bne.s	.free
	moveq	#2,d1
.system	bsr.w	card_put
	addq.w	#1,d0
	cmp.w	#FAT+FIRST_BLOCK,d0
	bne.s	.system
	move.w	#FAT+BLOCKS,d0
.past	bsr.w	card_put
	addq.w	#1,d0
	cmp.w	#FAT+64,d0
	bne.s	.past
	bra.w	card_done

* The directory entry at d0: its sub-number in d1, its game in d2; equal when it is free.
card_entry
	addq.w	#1,d0
	bsr.w	card_get
	move.w	d1,d2
	lsl.w	#8,d2
	addq.w	#1,d0
	bsr.w	card_get
	move.b	d1,d2
	subq.w	#2,d0
	bsr.w	card_get
	cmp.b	#$FF,d1
	rts

* The entry of game d5, sub-number d6: equal and its offset in d0, or not equal.
card_find
	move.w	#DIRECTORY,d0
.next	bsr.s	card_entry
	beq.s	.no
	cmp.w	d2,d5
	bne.s	.no
	cmp.b	d1,d6
	beq.s	.done
.no	addq.w	#4,d0
	cmp.w	#FAT,d0
	bne.s	.next
	moveq	#1,d1
.done	rts

card_missing
	move.b	#$82,d0
	rts

* Command 1: the sub-numbers game d5 has, a bit each.
card_search
	moveq	#0,d3
	move.w	#DIRECTORY,d0
.next	bsr.s	card_entry
	beq.s	.no
	cmp.w	d2,d5
	bne.s	.no
	and.w	#15,d1
	bset	d1,d3
.no	addq.w	#4,d0
	cmp.w	#FAT,d0
	bne.s	.next
	move.w	d3,BIOS_CARD_SUB
	moveq	#0,d0
	rts

* Command 2: the data to a1, BIOS_CARD_SIZE bytes of it at the most.
card_load
	bsr.s	card_find
	bne.s	card_missing
	addq.w	#3,d0
	bsr.w	card_get
	move.w	BIOS_CARD_SIZE,d4
.block	move.w	d1,d3				d3: the block
	move.w	d3,d0
	lsl.w	#6,d0
	moveq	#64-1,d2
.byte	tst.w	d4
	beq.s	.done
	bsr.w	card_get
	move.b	d1,(a1)+
	addq.w	#1,d0
	subq.w	#1,d4
	dbra	d2,.byte
	move.w	d3,d0
	add.w	#FAT,d0
	bsr.w	card_get
	cmp.b	#FIRST_BLOCK,d1
	bcc.s	.block
.done	moveq	#0,d0
	rts

* The blocks a chain has, from the entry at d0: in d3.
card_length
	moveq	#0,d3
	addq.w	#3,d0
.next	bsr.w	card_get
	cmp.b	#FIRST_BLOCK,d1
	bcs.s	.done
	addq.w	#1,d3
	move.w	d1,d0
	add.w	#FAT,d0
	bra.s	.next
.done	rts

* Frees the entry at d0 and its blocks.
card_free
	moveq	#0,d1
	addq.w	#3,d0
	bsr.w	card_get
	move.w	d1,d3
	subq.w	#3,d0
	move.w	#$FF,d1
	bsr.w	card_put
.next	cmp.b	#FIRST_BLOCK,d3
	bcs.s	.done
	move.w	d3,d0
	add.w	#FAT,d0
	bsr.w	card_get
	move.w	d1,d3
	moveq	#0,d1
	bsr.w	card_put
	bra.s	.next
.done	rts

* Command 4: the entry and its blocks are free again.
card_delete
	bsr.w	card_find
	bne.w	card_missing
	bsr.s	card_free
	bra.w	card_done

* Command 3: BIOS_CARD_SIZE bytes from a1, instead of the same game's and sub-number's data. (SNK's deletes
* the old data after it has saved the new when both fit.)
card_save
	moveq	#0,d4				d4: the blocks it needs
	move.w	BIOS_CARD_SIZE,d4
	add.l	#63,d4
	lsr.l	#6,d4
	bne.s	.count
	moveq	#1,d4
.count	moveq	#0,d2				d2: the free ones
	move.w	#FAT+FIRST_BLOCK,d0
.block	bsr.w	card_get
	tst.b	d1
	bne.s	.used
	addq.w	#1,d2
.used	addq.w	#1,d0
	cmp.w	#FAT+BLOCKS,d0
	bne.s	.block
	move.w	d2,a2
	bsr.w	card_find
	bne.s	.room
	move.w	d0,a3
	bsr.w	card_length
	add.w	d3,a2
	move.w	a2,d2
	cmp.w	d4,d2
	bcs.s	.full
	move.w	a3,d0
	bsr.w	card_free
.room	move.w	a2,d2
	cmp.w	d4,d2
	bcs.s	.full
	move.w	#DIRECTORY,d0
.entry	bsr.w	card_entry
	beq.s	.make
	addq.w	#4,d0
	bra.s	.entry				(there are more entries than blocks)
.full	move.b	#$84,d0
	rts
.make	move.b	d6,d1
	bsr.w	card_put
	addq.w	#1,d0
	move.w	d5,d1
	lsr.w	#8,d1
	bsr.w	card_put
	addq.w	#1,d0
	move.b	d5,d1
	bsr.w	card_put
	addq.w	#1,d0				d0: where the next block's number goes
	moveq	#0,d5
	move.w	BIOS_CARD_SIZE,d5		d5: the bytes left
	moveq	#FIRST_BLOCK,d3			d3: the block
	bra.s	.next
.look	addq.w	#1,d3
.next	move.w	d0,-(sp)
	move.w	d3,d0
	add.w	#FAT,d0
	bsr.w	card_get
	move.w	(sp)+,d0
	tst.b	d1
	bne.s	.look
	move.b	d3,d1
	bsr.w	card_put
	move.w	d3,d0
	add.w	#FAT,d0
	moveq	#1,d1				the last, until there is another
	bsr.w	card_put
	move.w	d0,-(sp)
	move.w	d3,d0
	lsl.w	#6,d0
	moveq	#64-1,d2
.byte	moveq	#0,d1
	tst.w	d5
	beq.s	.pad
	move.b	(a1)+,d1
	subq.w	#1,d5
.pad	bsr.w	card_put
	addq.w	#1,d0
	dbra	d2,.byte
	move.w	(sp)+,d0
	subq.w	#1,d4
	bne.s	.look
	bra.w	card_done

* Command 5: the title of the card's data number BIOS_CARD_SIZE, 20 bytes to a1, and what it is.
card_title
	move.w	BIOS_CARD_SIZE,d3
	move.w	#DIRECTORY,d0
.next	bsr.w	card_entry
	beq.s	.no
	dbra	d3,.no
	move.b	d1,BIOS_CARD_SUB
	move.w	d2,BIOS_CARD_FCB
	addq.w	#1,BIOS_CARD_SIZE
	addq.w	#3,d0
	bsr.w	card_get
	move.w	d1,d0
	lsl.w	#6,d0
	moveq	#20-1,d2
	bra.s	card_to_ram
.no	addq.w	#4,d0
	cmp.w	#FAT,d0
	bne.s	.next
	bra.w	card_missing

* Command 7: the user's name to a1.
card_name_load
	move.w	#$10,d0
	moveq	#16-1,d2
card_to_ram
.next	bsr.w	card_get
	move.b	d1,(a1)+
	addq.w	#1,d0
	dbra	d2,.next
	moveq	#0,d0
	rts

* Command 6: the user's name from a1.
card_name_save
	move.w	#$0F,d0
	moveq	#1,d1
	bsr.w	card_put
	moveq	#16-1,d2
.next	addq.w	#1,d0
	move.b	(a1)+,d1
	bsr.w	card_put
	dbra	d2,.next
	moveq	#0,d0
	rts

* ---------------------------------------------------------------------------------------------------
* The clock chip, on the MVS: REG_RTCCTRL has its data in bit 0, clock 1 and strobe 2; REG_STATUS_A its data
* out in bit 7. It wants a microsecond between two edges.

* READ_CALENDAR: the date and time to BIOS_YEAR and on, in BCD.
read_calendar
	tst.b	BIOS_MVS_FLAG
	beq.s	clock_none
	movem.l	d0-d3/a0,-(sp)
	moveq	#3,d0				time read
	bsr.w	clock_command
	moveq	#1,d0				register shift
	bsr.w	clock_command
	lea	BIOS_SECOND+1,a0
	moveq	#4-1,d2
.byte	moveq	#8,d3				seconds, minutes, hours, the day
	bsr.s	clock_bits
	move.b	d1,-(a0)
	cmp.w	#1,d2				the weekday's place comes before the day's
	bne.s	.next
	subq.l	#1,a0
.next	dbra	d2,.byte
	moveq	#4,d3
	bsr.s	clock_bits
	move.b	d1,BIOS_WEEKDAY
	moveq	#4,d3
	bsr.s	clock_bits
	cmp.b	#10,d1				the month is binary in the chip
	bcs.s	.month
	addq.b	#6,d1
.month	move.b	d1,BIOS_MONTH
	moveq	#8,d3
	bsr.s	clock_bits
	move.b	d1,BIOS_YEAR
	movem.l	(sp)+,d0-d3/a0
clock_none
how_to_play
	rts

* The chip's next d3 bits, in d1.
clock_bits
	moveq	#0,d1
	moveq	#0,d0
.next	btst	#7,REG_STATUS_A
	beq.s	.zero
	bset	d0,d1
.zero	move.b	#0,REG_RTCCTRL
	nop
	nop
	move.b	#2,REG_RTCCTRL
	nop
	nop
	move.b	#0,REG_RTCCTRL
	addq.w	#1,d0
	cmp.w	d3,d0
	bne.s	.next
	rts

* SETUP_CALENDAR: the date and time at BIOS_YEAR to the chip.
setup_calendar
	tst.b	BIOS_MVS_FLAG
	beq.s	clock_none
	movem.l	d0-d3,-(sp)
	moveq	#1,d0				register shift
	bsr.s	clock_command
	move.b	BIOS_SECOND,d0
	bsr.s	clock_byte
	move.b	BIOS_MINUTE,d0
	bsr.s	clock_byte
	move.b	BIOS_HOUR,d0
	bsr.s	clock_byte
	move.b	BIOS_DAY,d0
	bsr.s	clock_byte
	move.b	BIOS_MONTH,d0
	cmp.b	#$10,d0
	bcs.s	.month
	subq.b	#6,d0
.month	lsl.b	#4,d0
	or.b	BIOS_WEEKDAY,d0
	bsr.s	clock_byte
	move.b	BIOS_YEAR,d0
	bsr.s	clock_byte
	moveq	#2,d0				time set
	bsr.s	clock_command
	moveq	#0,d0				register hold: the counters run
	bsr.s	clock_command
	movem.l	(sp)+,d0-d3
	rts

* Four bits of d0, then the strobe.
clock_command
	moveq	#4,d3
	bsr.s	clock_send
	move.b	#4,REG_RTCCTRL
	nop
	nop
	move.b	#0,REG_RTCCTRL
	moveq	#30,d3				time read takes 20 microseconds
.wait	dbra	d3,.wait
	rts

clock_byte
	moveq	#8,d3
* d3 bits of d0, the lowest first; changes d0-d3.
clock_send
.next	moveq	#1,d1
	and.b	d0,d1
	move.b	d1,REG_RTCCTRL
	nop
	nop
	addq.b	#2,d1
	move.b	d1,REG_RTCCTRL
	nop
	nop
	lsr.b	#1,d0
	subq.w	#1,d3
	bne.s	.next
	rts

system_end
	.endlogical
