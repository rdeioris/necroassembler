; AdLib: an electric piano on the OPL2 FM chip (ports 388h/389h), playing a round in four voices.
; Sets up one instrument from two operators (a modulator and a carrier) on four of the chip's
; nine channels and plays "Frere Jacques" as a canon, each voice entering two bars after the
; last, in a different octave. Bars on screen show each voice's notes. Esc returns to DOS.
;
;   necro -t dos -o adlib.com examples/dos/adlib.s

        bits 16
        cpu 8086
        org 100h

; The OPL2 (YM3812) has 9 channels; each has two operators, sine oscillators with their own
; envelope. In FM mode the first (the modulator) bends the phase of the second (the carrier),
; which is what is heard: the more modulation, the brighter the sound. The chip has 244
; registers behind two ports: write the register number to 388h, wait 3.3 us, write the value
; to 389h, wait 23 us (the chip is slow; reading 388h a few times takes the time).
;
; Operator registers (one per operator: operators 0-2 and 3-5 make channels 0-2, 8-10 and 11-13
; channel 3; base + operator offset):
;   20h  tremolo, vibrato, sustain (EG type), KSR, frequency multiplier (bits 0-3)
;   40h  key scale level (bits 6-7), total level (bits 0-5: attenuation, 0 = loudest)
;   60h  attack rate (bits 4-7), decay rate (0-3)        15 = fastest
;   80h  sustain level (bits 4-7), release rate (0-3)
;   E0h  waveform (0 = sine; 01h must have bit 5 set to allow others)
; Channel registers (base + channel):
;   A0h  frequency number, low 8 bits
;   B0h  key on (bit 5), block = octave (bits 2-4), frequency number bits 8-9
;   C0h  feedback of the modulator into itself (bits 1-3), connection (bit 0: 0 = FM)
; The pitch is f = fnum * 49716 / 2^(20 - block).

VOICES  equ 4
EIGHTH  equ 12                  ; frames (1/70 s) per eighth note

C_BG    equ 0
C_TEXT  equ 1
C_DIM   equ 2
C_TRACK equ 3
C_VOICE equ 4                   ; 4 colours

start:
        cld
        mov ax, 1130h           ; ES:BP = the BIOS 8x8 font
        mov bh, 3
        int 10h
        mov [font], bp
        mov [font+2], es
        mov ax, 13h
        int 10h
        mov al, 0
        mov si, palette
        mov cx, 8
        call set_palette
        mov ax, 0a000h
        mov es, ax
        call draw_screen

        ; every register to 0: all channels silent, nothing left over from another program
        mov ah, 1
.clear: xor al, al
        call opl
        inc ah
        cmp ah, 0f6h
        jb .clear
        mov ax, 0120h           ; register 01h: allow the other waveforms (bit 5)
        call opl

        ; the instrument on channels 0-3
        xor bx, bx
.voice: mov ah, [modulators+bx] ; operator offsets
        mov si, instrument
        call set_operator
        mov ah, [carriers+bx]
        call set_operator
        mov ah, 0c0h            ; feedback 3, FM
        add ah, bl
        lodsb
        call opl
        inc bx
        cmp bx, VOICES
        jb .voice

main:
        call wait_retrace
        xor bx, bx
.voice: call play_voice
        inc bx
        cmp bx, VOICES
        jb .voice
        call draw_bars
        mov ah, 1               ; Esc?
        int 16h
        jz main
        mov ah, 0
        int 16h
        cmp ah, 1
        jne main
        xor bx, bx              ; all keys off
.off:   mov ah, 0b0h
        add ah, bl
        xor al, al
        call opl
        inc bx
        cmp bx, VOICES
        jb .off
        mov ax, 3
        int 10h
        mov ax, 4c00h
        int 21h

; AH = register, AL = value
opl:
        push ax
        push cx
        push dx
        mov dx, 388h
        xchg al, ah
        out dx, al              ; the register number
        mov cx, 6
.wait1: in al, dx               ; each read of the status port takes about 0.6 us on the ISA bus
        loop .wait1
        inc dx
        mov al, ah
        out dx, al              ; the value
        dec dx
        mov cx, 35
.wait2: in al, dx
        loop .wait2
        pop dx
        pop cx
        pop ax
        ret

; AH = operator offset, SI = its 5 registers' values (20h, 40h, 60h, 80h, E0h): advances SI
set_operator:
        push bx
        mov bx, op_regs
.reg:   mov cl, ah
        add ah, [bx]
        lodsb
        call opl
        mov ah, cl
        inc bx
        cmp bx, op_regs+5
        jb .reg
        pop bx
        ret

; ---------------------------------------------------------------------------------------------
; the round

; BX = voice: wait for its turn to start, then count down its note, and start the next one
play_voice:
        mov si, bx
        shl si, 1
        cmp word [wait_+si], 0
        je .playing
        dec word [wait_+si]
        ret
.playing:
        cmp byte [level+bx], 0  ; the bar fades
        je .count
        dec byte [level+bx]
.count: dec byte [left+bx]
        jnz .done
        mov di, [pos+si]        ; the next note: number (60 = C4) and length in eighths
        mov al, [tune+di+1]
        mov cl, EIGHTH
        mul cl
        mov [left+bx], al
        mov al, [tune+di]
        add al, [transpose+bx]
        mov [note+bx], al
        add di, 2
        cmp byte [tune+di], 0
        jne .next
        xor di, di
.next:  mov [pos+si], di
        mov byte [level+bx], 63

        ; note number -> block and frequency number: block = note / 12 - 1
        xor ah, ah
        mov cl, 12
        div cl
        dec al
        shl al, 1
        shl al, 1               ; block in bits 2-4
        mov dl, al
        mov al, ah              ; the semitone's frequency number
        xor ah, ah
        mov di, ax
        shl di, 1
        mov cx, [fnums+di]
        or dl, ch               ; fnum bits 8-9
        mov ah, 0b0h            ; key off first, so that the envelope starts again
        add ah, bl
        mov al, dl
        call opl
        mov ah, 0a0h
        add ah, bl
        mov al, cl
        call opl
        mov ah, 0b0h            ; key on
        add ah, bl
        mov al, dl
        or al, 20h
        call opl
.done:  ret

; ---------------------------------------------------------------------------------------------
; the screen

draw_screen:
        mov si, title
        mov di, 12*320 + (320 - 29*8)/2
        mov bl, C_TEXT
        call draw_string
        mov si, subtitle
        mov di, 26*320 + (320 - 33*8)/2
        mov bl, C_DIM
        call draw_string
        xor bx, bx
.voice: mov al, bl
        add al, '1'
        mov [voice_name+6], al
        mov si, voice_name
        mov ax, bx
        mov cl, 5
        shl ax, cl              ; y = 56 + voice * 32
        add ax, 56
        call row_offset
        add di, 16
        push bx
        mov bl, C_DIM
        call draw_string
        pop bx
        inc bx
        cmp bx, VOICES
        jb .voice
        mov si, footer
        mov di, 184*320 + (320 - 31*8)/2
        mov bl, C_DIM
        jmp draw_string

; each voice: its note's name and a bar as long as the note's level
draw_bars:
        xor bx, bx
.voice: mov ax, bx
        mov cl, 5
        shl ax, cl
        add ax, 56
        call row_offset
        push di
        add di, 80              ; the note name, or blanks before the voice starts
        mov si, blank
        mov al, [note+bx]
        test al, al
        jz .name
        xor ah, ah
        mov cl, 12
        div cl
        dec al
        add al, '0'             ; the octave
        mov cl, ah
        xor ch, ch
        mov si, cx
        shl si, 1
        mov cx, [names+si]      ; CL = letter, CH = '#' or space
        mov [name], cl
        mov si, name+1
        cmp ch, '#'
        jne .octave
        mov [si], ch
        inc si
.octave:
        mov ah, ' '
        mov [si], ax
        mov si, name
.name:  push bx
        mov bx, C_BG*256 + C_TEXT
        call draw_string_bg
        pop bx
        pop di
        add di, 112 - 2*320     ; the bar: level * 3 pixels, the rest track colour
        mov al, [level+bx]
        mov cl, 3
        mul cl
        mov cx, ax              ; CX = the lit part's width
        mov dx, 12
.row:   push di
        push cx
        mov al, C_VOICE
        add al, bl
        rep stosb
        pop cx
        push cx
        neg cx                  ; the rest: 189 - width
        add cx, 63*3
        mov al, C_TRACK
        rep stosb
        pop cx
        pop di
        add di, 320
        dec dx
        jnz .row
        inc bx
        cmp bx, VOICES
        jae .done
        jmp .voice
.done:  ret

; AX = y -> DI = y * 320
row_offset:
        push cx
        mov cl, 6
        shl ax, cl
        mov di, ax
        shl ax, 1
        shl ax, 1
        add di, ax
        pop cx
        ret

; SI = zero-terminated string, DI = top left, BL = colour: the BIOS's 8x8 font
draw_string:
        mov bh, 0ffh            ; no background
; the same with BH = background colour
draw_string_bg:
.char:  lodsb
        test al, al
        jz .done
        push si
        push ds
        xor ah, ah              ; the glyph: 8 bytes, one a row, bit 7 = the left pixel
        mov cl, 3
        shl ax, cl
        lds si, [font]
        add si, ax
        mov dx, 8
.row:   lodsb
        mov ah, al
        mov cx, 8
.bit:   mov al, bh
        shl ah, 1
        jnc .put
        mov al, bl
.put:   cmp al, 0ffh
        je .skip
        mov [es:di], al
.skip:  inc di
        loop .bit
        add di, 320-8
        dec dx
        jnz .row
        sub di, 8*320-8
        pop ds
        pop si
        jmp short .char
.done:  ret

wait_retrace:
        mov dx, 3dah
.in:    in al, dx
        test al, 8
        jnz .in
.out:   in al, dx
        test al, 8
        jz .out
        ret

; AL = first colour, SI = RGB triples (0..63), CX = colours
set_palette:
        mov dx, 3c8h
        out dx, al
        inc dx
        mov ax, cx
        add cx, cx
        add cx, ax
.next:  lodsb
        out dx, al
        loop .next
        ret

; ---------------------------------------------------------------------------------------------
; data

; the electric piano: 20h, 40h, 60h, 80h, E0h for the modulator, the same for the carrier,
; then C0h
instrument:
        db 01h                  ; modulator: multiplier 1, envelope decays (no sustain)
        db 1ch                  ;   level 28: moderate modulation, a soft attack's brightness
        db 0f2h                 ;   attack 15 (instant), decay 2
        db 74h                  ;   sustain level 7, release 4
        db 00h                  ;   sine
        db 01h                  ; carrier: multiplier 1
        db 00h                  ;   level 0: full volume
        db 0f3h                 ;   attack 15, decay 3
        db 55h                  ;   sustain level 5, release 5
        db 00h                  ;   sine
        db 06h                  ; feedback 3, FM connection

op_regs    db 20h, 40h, 60h, 80h, 0e0h
modulators db 00h, 01h, 02h, 08h
carriers   db 03h, 04h, 05h, 0bh

; frequency numbers of C, C#, D ... B within a block
fnums   dw 345, 365, 387, 410, 435, 460, 488, 517, 547, 580, 615, 651

; Frere Jacques: note (60 = middle C), length in eighths; 0 ends
tune:
        db 60,2, 62,2, 64,2, 60,2, 60,2, 62,2, 64,2, 60,2
        db 64,2, 65,2, 67,4, 64,2, 65,2, 67,4
        db 67,1, 69,1, 67,1, 65,1, 64,2, 60,2, 67,1, 69,1, 67,1, 65,1, 64,2, 60,2
        db 60,2, 55,2, 60,4, 60,2, 55,2, 60,4
        db 0

; each voice: octave shift, and frames to wait before it starts (two bars apart)
transpose db 12, 0, 12, -12
wait_     dw 0, 16*EIGHTH, 32*EIGHTH, 48*EIGHTH

palette:
        db 0, 2, 10             ; 0 background
        db 63, 63, 63           ; 1 text
        db 34, 38, 52           ; 2 dim text
        db 6, 8, 20             ; 3 empty bar
        db 63, 30, 30           ; 4-7 the voices
        db 63, 52, 16
        db 24, 60, 32
        db 24, 44, 63

names      db "C C#D D#E F F#G G#A A#B "
title      db "ADLIB: YAMAHA OPL2 FM AT 388H", 0
subtitle   db "FRERE JACQUES, A ROUND IN 4 PARTS", 0
footer     db "ONE INSTRUMENT: 2 OPERATORS, FM", 0
voice_name db "VOICE 1", 0
name       db "C 4", 0
blank      db "   ", 0

font    dd 0
pos     dw 0, 0, 0, 0
left    db 1, 1, 1, 1
note    db 0, 0, 0, 0
level   db 0, 0, 0, 0
