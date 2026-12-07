; Audio: Beethoven's Ode to Joy on the PC speaker, with the notes lit on a piano keyboard.
; The speaker is driven by channel 2 of the 8253/8254 timer: a square wave whose pitch is
; 1193182 Hz divided by a 16-bit divisor (ports 43h and 42h), switched on and off through port
; 61h. The screen shows the note, its divisor and the frequency that gives. Esc returns to DOS.
;
;   necro -t dos -o audio.com examples/dos/audio.s

        bits 16
        cpu 8086
        org 100h

; The PIT (programmable interval timer) has three counters fed with 1.193182 MHz. Counter 0 is
; the system clock (IRQ 0), counter 1 refreshes the DRAM and counter 2's output goes to the
; speaker, through an AND gate controlled by port 61h:
;
;   port 43h  command: B6h = counter 2 (bits 7-6 = 10), low byte then high byte (11),
;             mode 3, square wave (011), binary (0)
;   port 42h  counter 2's divisor, low byte then high byte: the output toggles every
;             divisor/2 input clocks, so the tone is 1193182 / divisor Hz
;   port 61h  bit 0 lets counter 2 count (its gate), bit 1 connects its output to the speaker;
;             the other bits belong to other hardware, so read, change and write back
;
; The speaker can only be fully in or fully out: one square wave at a time, no volume.

C_BG     equ 0
C_WHITE  equ 1
C_BLACKK equ 2
C_LIT    equ 3
C_TEXT   equ 4
C_DIM    equ 5
C_FRAME  equ 6

PIANO_Y  equ 92
EIGHTH   equ 15                 ; frames (1/70 s) per eighth note: 140 crotchets a minute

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
        mov cx, 7
        call set_palette
        mov ax, 0a000h
        mov es, ax

        mov si, title
        mov di, 20*320 + (320 - 25*8)/2
        mov bl, C_TEXT
        call draw_string
        mov si, subtitle
        mov di, 34*320 + (320 - 27*8)/2
        mov bl, C_DIM
        call draw_string
        mov di, (PIANO_Y-4)*320 + 16    ; a frame around the keyboard
        mov cx, 288
        mov dx, 72
        mov al, C_FRAME
        call fill_rect
        mov byte [note], 0ffh
        call draw_piano

        mov al, 0b6h            ; counter 2: low then high byte, square wave
        out 43h, al
        mov word [song_at], song

main:
        call wait_retrace
        dec byte [left]         ; frames left of the current note
        jz .next
        cmp byte [left], 2      ; the last two frames are silent, so that repeated notes
        jne .wait               ; are heard as separate notes
        call speaker_off
        jmp short .wait
.next:  call next_note
.wait:  call check_esc
        jmp short main

next_note:
        mov si, [song_at]
        lodsw                   ; AL = note (0 = C4 ... 23 = B5, FFh rest, FEh end), AH = eighths
        cmp al, 0feh
        jne .play
        mov si, song            ; from the start
        lodsw
.play:  mov [song_at], si
        mov [note], al
        mov cl, ah              ; the length in frames
        mov al, EIGHTH
        mul cl
        mov [left], al
        cmp byte [note], 0ffh
        je .rest
        mov bl, [note]
        xor bh, bh
        shl bx, 1
        mov ax, [divisors+bx]
        mov [divisor], ax
        out 42h, al             ; the divisor, low byte then high byte
        mov al, ah
        out 42h, al
        in al, 61h              ; gate on, speaker on
        or al, 3
        out 61h, al
        jmp short .show
.rest:  call speaker_off
.show:  call draw_piano
        jmp show_note

speaker_off:
        in al, 61h
        and al, 0fch
        out 61h, al
        ret

; Esc (scan code 1) quits, with the speaker off
check_esc:
        mov ah, 1               ; INT 16h AH=1: is a key waiting?
        int 16h
        jz .no
        mov ah, 0               ; take it
        int 16h
        cmp ah, 1
        jne .no
        call speaker_off
        mov ax, 3
        int 10h
        mov ax, 4c00h
        int 21h
.no:    ret

wait_retrace:
        mov dx, 3dah
.in:    in al, dx
        test al, 8
        jnz .in
.out:   in al, dx
        test al, 8
        jz .out
        ret

; ---------------------------------------------------------------------------------------------
; the screen

; two octaves, C4 to B5: white keys first, then the black ones over them; [note] is lit
draw_piano:
        mov byte [pass], 0
.pass:  xor bx, bx              ; semitone
.key:   mov si, bx
        add si, si
        add si, bx              ; 3 bytes a key: x, black?
        mov al, [keys+si+2]
        cmp al, [pass]
        jne .skip
        mov di, PIANO_Y*320
        add di, [keys+si]
        mov cx, 19              ; white: 19x64
        mov dx, 64
        mov al, C_WHITE
        cmp byte [pass], 0
        je .size
        mov cx, 12              ; black: 12x38
        mov dx, 38
        mov al, C_BLACKK
.size:  cmp bl, [note]
        jne .fill
        mov al, C_LIT
.fill:  push bx
        call fill_rect
        pop bx
.skip:  inc bx
        cmp bx, 24
        jb .key
        inc byte [pass]
        cmp byte [pass], 2
        jb .pass
        ret

; "NOTE E5  DIVISOR 1810  659 HZ"
show_note:
        mov di, 172*320
        mov cx, 320
        mov dx, 8
        mov al, C_BG
        call fill_rect
        cmp byte [note], 0ffh
        je .done
        mov al, [note]          ; the name: a letter, maybe a sharp, then the octave
        xor ah, ah
        mov bl, 12
        div bl
        add al, '4'
        mov bl, ah
        xor bh, bh
        shl bx, 1
        mov dx, [names+bx]      ; DL = letter, DH = '#' or space
        mov [text+5], dl
        mov di, text+6
        cmp dh, '#'
        jne .octave
        mov [di], dh
        inc di
.octave:
        mov ah, ' '
        mov [di], ax
        mov ax, [divisor]
        mov di, text+18
        call four_digits
        mov dx, 12h             ; frequency = 1193182 / divisor
        mov ax, 34deh
        div word [divisor]
        mov di, text+24
        call four_digits
        mov si, text
        mov di, 172*320 + (320 - 31*8)/2
        mov bl, C_TEXT
        call draw_string
.done:  ret

; AX = 0..9999 -> four digits at DI, leading zeros as spaces
four_digits:
        mov bx, 10
        mov cx, 4
        add di, 3
.digit: xor dx, dx
        div bx
        add dl, '0'
        mov [di], dl
        dec di
        loop .digit
        inc di                  ; blank the leading zeros
        mov cx, 3
.blank: cmp byte [di], '0'
        jne .done
        mov byte [di], ' '
        inc di
        loop .blank
.done:  ret

; DI = top left, CX = width, DX = height, AL = colour
fill_rect:
.row:   push cx
        push di
        rep stosb
        pop di
        pop cx
        add di, 320
        dec dx
        jnz .row
        ret

; SI = zero-terminated string, DI = top left, BL = colour: the BIOS's 8x8 font
draw_string:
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
.bit:   shl ah, 1
        jnc .skip
        mov [es:di], bl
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

palette:
        db 2, 4, 12             ; 0 background
        db 58, 58, 54           ; 1 white keys
        db 6, 6, 8              ; 2 black keys
        db 63, 34, 8            ; 3 the note playing
        db 63, 63, 63           ; 4 text
        db 30, 34, 46           ; 5 dim text
        db 26, 14, 8            ; 6 the keyboard's frame

; PIT divisors, 1193182 / frequency, from C4 (261.6 Hz) to B5 (987.8 Hz)
divisors:
        dw 4561, 4305, 4063, 3835, 3620, 3417, 3225, 3044, 2873, 2712, 2560, 2416
        dw 2280, 2152, 2032, 1918, 1810, 1708, 1612, 1522, 1437, 1356, 1280, 1208

; each key: x, then 0 = white, 1 = black
keys:
        dw 20
        db 0
        dw 34
        db 1
        dw 40
        db 0
        dw 54
        db 1
        dw 60
        db 0
        dw 80
        db 0
        dw 94
        db 1
        dw 100
        db 0
        dw 114
        db 1
        dw 120
        db 0
        dw 134
        db 1
        dw 140
        db 0
        dw 160
        db 0
        dw 174
        db 1
        dw 180
        db 0
        dw 194
        db 1
        dw 200
        db 0
        dw 220
        db 0
        dw 234
        db 1
        dw 240
        db 0
        dw 254
        db 1
        dw 260
        db 0
        dw 274
        db 1
        dw 280
        db 0

names   db "C C#D D#E F F#G G#A A#B "

; the tune: note (12 = C5, FFh rest), length in eighths
C5 equ 12
D5 equ 14
E5 equ 16
F5 equ 17
G5 equ 19
G4 equ 7
song:
        db E5,2, E5,2, F5,2, G5,2, G5,2, F5,2, E5,2, D5,2
        db C5,2, C5,2, D5,2, E5,2, E5,3, D5,1, D5,4
        db E5,2, E5,2, F5,2, G5,2, G5,2, F5,2, E5,2, D5,2
        db C5,2, C5,2, D5,2, E5,2, D5,3, C5,1, C5,4
        db D5,2, D5,2, E5,2, C5,2, D5,2, E5,1, F5,1, E5,2, C5,2
        db D5,2, E5,1, F5,1, E5,2, D5,2, C5,2, D5,2, G4,4
        db E5,2, E5,2, F5,2, G5,2, G5,2, F5,2, E5,2, D5,2
        db C5,2, C5,2, D5,2, E5,2, D5,3, C5,1, C5,4
        db 0ffh,8
        db 0feh,0

title    db "PC SPEAKER: PIT CHANNEL 2", 0
subtitle db "ODE TO JOY, ONE SQUARE WAVE", 0
text     db "NOTE C 4  DIVISOR 0000  0000 HZ", 0

font     dd 0
song_at  dw 0
divisor  dw 0
note     db 0
left     db 1
pass     db 0
