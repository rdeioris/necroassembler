; The necroassembler logo for MS-DOS: VGA mode 13h and the PC speaker, plain 8086.
;
;   necro -t dos examples/dos/logo.s -o logo.com
;   dosbox logo.com
;
; The skull-shaped chip of the logo is drawn eight times larger over a plasma. Everything that
; moves, except the scroller, is done by changing the palette once per frame: the plasma cycles
; through 64 colours, a light sweeps across the face (every diagonal band of it has its own
; colour), the eyes and their glow pulse, and the title's gradient rolls. The PC speaker plays the
; PlayStation and Wii demos' song: it can make one tone at a time, so the lead takes over when it
; plays and the bass and the arpeggio share the rest, frame by frame. Any key quits.

        bits 16
        cpu 8086
        org 100h

LOGO_X  equ 88                  ; 18x14 cells of 8x8 pixels
LOGO_Y  equ 8
LOGO_W  equ 18*8
LOGO_H  equ 14*8
TITLE_Y equ 134
SUB_Y   equ 156
BAND_Y  equ 171                 ; the scroller: a line, 24 rows, a line
TEXT_Y  equ 176

; palette
C_HOLE   equ 1
C_SHADOW equ 2
C_PIN    equ 3
C_SIDE   equ 4
C_EYE    equ 5
C_GLOW   equ 6                  ; 8 colours, brightest first
C_BLACK  equ 14
C_TEXT   equ 15
C_FACE   equ 16                 ; 32 diagonal bands
C_TITLE  equ 48                 ; 16 rows
C_PLASMA equ 64                 ; 64 colours
C_BAND   equ 128
C_LINE   equ 129

start:
        cld
        mov ax, 1130h           ; ES:BP = the BIOS 8x8 font
        mov bh, 3
        int 10h
        mov [font], bp
        mov [font+2], es
        mov ax, 13h             ; 320x200, 256 colours
        int 10h

        mov al, 0
        mov si, fixed_rgb
        mov cx, 16
        call set_palette
        mov al, C_BAND
        mov si, band_rgb
        mov cx, 2
        call set_palette
        call animate_palette

        mov ax, 0a000h
        mov es, ax
        call draw_plasma
        mov di, (LOGO_Y+6)*320 + LOGO_X+6
        mov al, C_SHADOW
        call draw_logo
        mov di, LOGO_Y*320 + LOGO_X
        mov al, 0
        call draw_logo

        mov si, title
        mov di, TITLE_Y*320 + (320 - 14*16)/2
        call draw_big
        mov si, subtitle
        mov di, SUB_Y*320 + (320 - 25*8)/2
        call draw_small

        mov di, BAND_Y*320
        mov al, C_LINE
        mov cx, 320
        rep stosb
        mov al, C_BAND
        mov cx, 24*320
        rep stosb
        mov al, C_LINE
        mov cx, 320
        rep stosb
        call next_scroll_char

        mov al, 0b6h            ; PIT channel 2: square wave, low byte then high byte
        out 43h, al

main:
        call wait_retrace
        call animate_palette
        call scroll
        call music
        inc word [frame]
        mov ah, 1               ; a key?
        int 16h
        jz main
        mov ah, 0
        int 16h

        in al, 61h              ; speaker off
        and al, 0fch
        out 61h, al
        mov ax, 3               ; back to text mode
        int 10h
        mov dx, goodbye
        mov ah, 9
        int 21h
        mov ax, 4c00h
        int 21h

wait_retrace:
        mov dx, 3dah
.in:    in al, dx               ; wait for the end of the current retrace, then for the next one
        test al, 8
        jnz .in
.out:   in al, dx
        test al, 8
        jz .out
        ret

; AL = first colour, SI = RGB triples (0..63), CX = colours
set_palette:
        jcxz .done
        mov dx, 3c8h
        out dx, al
        inc dx
        mov ax, cx
        add cx, cx
        add cx, ax
.next:  lodsb
        out dx, al
        loop .next
.done:  ret

animate_palette:
        ; the plasma: 64 colours, rotated one step every other frame
        mov bx, [frame]
        shr bx, 1
        and bx, 63
        mov cx, 64
        sub cx, bx
        mov ax, bx
        add bx, bx
        add bx, ax
        lea si, [plasma_rgb+bx]
        mov al, C_PLASMA
        push cx
        call set_palette
        pop ax
        add al, C_PLASMA
        mov cx, [frame]
        shr cx, 1
        and cx, 63
        mov si, plasma_rgb
        call set_palette

        ; the face: band S is lit, its neighbours less
        mov dx, 3c8h
        mov al, C_FACE
        out dx, al
        inc dx
        mov bx, [frame]
        shr bx, 1
        and bx, 127
        sub bx, 24              ; S: off the face most of the time
        xor cx, cx
.band:  mov ax, cx
        sub ax, bx
        jns .pos
        neg ax
.pos:   xor si, si
        cmp ax, 3
        jae .lit
        mov si, ax
        mov al, [shine+si]
        xor ah, ah
        mov si, ax
.lit:   mov ax, 58              ; #E9E4CF
        call out_brighter
        mov ax, 57
        call out_brighter
        mov ax, 51
        call out_brighter
        inc cx
        cmp cx, 32
        jb .band

        ; the title: 16 rows of a 32-colour gradient, rolling
        mov al, C_TITLE
        dec dx
        out dx, al
        inc dx
        mov bx, [frame]
        shr bx, 1
        shr bx, 1
        xor cx, cx
.row:   mov si, bx
        add si, cx
        and si, 31
        mov ax, si
        add si, si
        add si, ax
        mov al, [title_rgb+si]
        out dx, al
        mov al, [title_rgb+si+1]
        out dx, al
        mov al, [title_rgb+si+2]
        out dx, al
        inc cx
        cmp cx, 16
        jb .row

        ; the eyes: brightness K pulses between 29 and 59, the glow fades out from it
        mov bx, [frame]
        mov ax, bx
        add bx, bx
        add bx, ax
        and bx, 255
        mov al, [sine+bx]
        sar al, 1
        add al, 44
        mov [eye], al
        dec dx
        mov al, C_EYE
        out dx, al
        inc dx
        mov al, [eye]           ; #7DFF4F
        shr al, 1
        out dx, al
        mov al, [eye]
        out dx, al
        shr al, 1
        shr al, 1
        out dx, al
        mov cx, 7
.glow:  mov al, [eye]
        mul cl
        shr ax, 1
        shr ax, 1
        shr ax, 1
        mov ah, al
        shr al, 1
        shr al, 1
        out dx, al
        mov al, ah
        out dx, al
        shr al, 1
        shr al, 1
        out dx, al
        dec cx
        jns .glow
        ret

; sends min(63, AX + SI)
out_brighter:
        add ax, si
        cmp ax, 63
        jbe .ok
        mov ax, 63
.ok:    out dx, al
        ret

; the sum of four sines: along x, along y, along the diagonal and around the centre
draw_plasma:
        xor di, di
        xor bp, bp              ; y
.row:   mov bx, bp
        mov ax, bx
        add bx, bx
        add bx, ax
        and bx, 255
        mov al, [sine+bx]
        mov [row_wave], al
        mov ax, bp
        sub ax, 100
        imul ax
        mov [dy2], ax
        xor cx, cx              ; x
.col:   mov ax, cx
        sub ax, 160
        imul ax
        add ax, [dy2]           ; distance squared, >> 6
        shl ax, 1
        shl ax, 1
        mov bl, ah
        xor bh, bh
        mov al, [sine+bx]
        add al, [row_wave]
        mov bx, cx
        add bx, bx
        and bx, 255
        add al, [sine+bx]
        mov bx, cx
        add bx, bp
        and bx, 255
        add al, [sine+bx]
        sar al, 1
        and al, 63
        add al, C_PLASMA
        stosb
        inc cx
        cmp cx, 320
        jb .col
        inc bp
        cmp bp, 200
        jb .row
        ret

; DI = top left; AL = 0 for the logo, or one colour for all of it (the shadow)
draw_logo:
        mov [fill], al
        xor bp, bp              ; y
.row:   xor cx, cx              ; x
.col:   mov bx, bp
        shr bx, 1
        shr bx, 1
        shr bx, 1
        mov al, 18
        mul bl
        mov bx, cx
        shr bx, 1
        shr bx, 1
        shr bx, 1
        add bx, ax
        mov al, [logo+bx]
        cmp al, '.'
        je .skip
        mov ah, [fill]
        test ah, ah
        jz .color
        mov al, ah
        jmp short .put
.color: call logo_color
.put:   mov [es:di], al
.skip:  inc di
        inc cx
        cmp cx, LOGO_W
        jb .col
        add di, 320 - LOGO_W
        inc bp
        cmp bp, LOGO_H
        jb .row
        ret

; AL = cell, CX = x, BP = y in the logo -> AL = colour
logo_color:
        cmp al, 'd'
        jne .side
        mov ax, cx              ; the diagonal band
        add ax, bp
        shr ax, 1
        shr ax, 1
        shr ax, 1
        add al, C_FACE
        ret
.side:  cmp al, 'c'
        jne .pin
        mov al, C_SIDE
        ret
.pin:   cmp al, 'b'
        jne .eye
        mov al, C_PIN
        ret
.eye:   cmp al, 'a'
        jne .hole
        mov al, C_EYE
        ret
.hole:  cmp al, 'k'
        jne .glow
        mov al, C_HOLE
        ret
.glow:  ; an eye socket, 32x32 pixels with the eye in the middle: the glow colour depends on the
        ; distance from the eye
        mov ax, cx
        sub ax, 32
        cmp cx, 72
        jb .left
        sub ax, 48
.left:  add ax, ax              ; |2x - 31|
        sub ax, 31
        jns .x
        neg ax
.x:     mov bx, ax
        mov ax, bp
        sub ax, 5*8
        add ax, ax
        sub ax, 31
        jns .y
        neg ax
.y:     cmp ax, bx
        jae .far
        mov ax, bx
.far:   sub ax, 15              ; the eye covers 0..15
        shr ax, 1
        dec ax
        cmp ax, 7
        jbe .ok
        mov ax, 7
.ok:    add al, C_GLOW
        ret

; AL = character -> its 8 rows in glyph
get_glyph:
        push si
        push di
        push ds
        push es
        xor ah, ah
        mov si, ax
        shl si, 1
        shl si, 1
        shl si, 1
        add si, [font]
        mov ax, [font+2]
        push cs
        pop es
        mov di, glyph
        mov ds, ax
        mov cx, 8
        rep movsb
        pop es
        pop ds
        pop di
        pop si
        ret

; SI = string, DI = top left: twice the size, with a shadow
draw_big:
.char:  lodsb
        test al, al
        jz .done
        call get_glyph
        push di
        add di, 2*320 + 2
        mov byte [color], C_BLACK
        call big_glyph
        pop di
        push di
        mov byte [color], 0
        call big_glyph
        pop di
        add di, 16
        jmp short .char
.done:  ret

; the glyph at DI, 16x16; colour 0 is the title gradient
big_glyph:
        xor bx, bx
.row:   mov ah, [glyph+bx]
        mov cx, 8
        push di
.bit:   shl ah, 1
        jnc .next
        mov al, [color]
        test al, al
        jnz .put
        mov al, bl
        add al, al
        add al, C_TITLE
.put:   mov [es:di], al
        mov [es:di+1], al
        cmp byte [color], 0
        jne .same
        inc al
.same:  mov [es:di+320], al
        mov [es:di+321], al
.next:  add di, 2
        loop .bit
        pop di
        add di, 2*320
        inc bx
        cmp bx, 8
        jb .row
        ret

; SI = string, DI = top left: 8x8, with a shadow
draw_small:
.char:  lodsb
        test al, al
        jz .done
        call get_glyph
        push di
        add di, 321
        mov byte [color], C_BLACK
        call small_glyph
        pop di
        mov byte [color], C_TEXT
        call small_glyph
        add di, 8
        jmp short .char
.done:  ret

small_glyph:
        push di
        xor bx, bx
.row:   mov ah, [glyph+bx]
        mov cx, 8
        push di
.bit:   shl ah, 1
        jnc .next
        mov al, [color]
        mov [es:di], al
.next:  inc di
        loop .bit
        pop di
        add di, 320
        inc bx
        cmp bx, 8
        jb .row
        pop di
        ret

; moves the scroller 2 pixels left and draws the next column of the current character
scroll:
        push ds
        mov ax, es
        mov ds, ax
        mov di, TEXT_Y*320
        mov dx, 16
.row:   lea si, [di+2]
        mov cx, 159
        rep movsw
        add di, 2
        dec dx
        jnz .row
        pop ds
        mov cl, [column]
        mov ah, 80h
        shr ah, cl
        mov di, TEXT_Y*320 + 318
        xor bx, bx
.pixel: mov al, C_BAND
        test [scroll_glyph+bx], ah
        jz .put
        mov al, C_LINE
.put:   mov [es:di], al
        mov [es:di+1], al
        mov [es:di+320], al
        mov [es:di+321], al
        add di, 2*320
        inc bx
        cmp bx, 8
        jb .pixel
        inc byte [column]
        cmp byte [column], 8
        jb .done
        mov byte [column], 0
        call next_scroll_char
.done:  ret

next_scroll_char:
        mov si, [message_at]
        lodsb
        test al, al
        jnz .ok
        mov si, message
        lodsb
.ok:    mov [message_at], si
        call get_glyph
        mov ax, [glyph]
        mov [scroll_glyph], ax
        mov ax, [glyph+2]
        mov [scroll_glyph+2], ax
        mov ax, [glyph+4]
        mov [scroll_glyph+4], ax
        mov ax, [glyph+6]
        mov [scroll_glyph+6], ax
        ret

; One frame of the song: a step (a 16th note) lasts 8 frames, 131 BPM at 70 Hz.
music:
        cmp byte [tick], 0
        jne .play
        mov bx, [step]
        mov al, [song+bx]
        test al, al
        jz .arp
        mov [bass], al
.arp:   mov al, [song+SONG_STEPS+bx]
        test al, al
        jz .lead
        mov [arp], al
.lead:  mov al, [song+2*SONG_STEPS+bx]
        test al, al
        jz .drum
        mov [lead], al
        mov byte [lead_left], 12
.drum:  mov al, [song+3*SONG_STEPS+bx]
        mov [drum], al

.play:  mov al, [tick]
        mov ah, [drum]
        cmp al, 2               ; drums take the first two frames of their step
        jae .tone
        test ah, KICK
        jz .snare
        mov bx, 2*C2            ; a falling thump
        test al, al
        jz .kick
        mov bx, 2*E1
.kick:  mov ax, [divisors+bx]
        jmp short .sound
.snare: test ah, SNARE
        jz .hat
        call random
        and ax, 0fffh
        add ax, 600
        jmp short .sound
.hat:   test ah, HAT
        jz .tone
        test al, al
        jnz .tone
        call random
        and ax, 7fh
        add ax, 40
        jmp short .sound
.tone:  mov bl, [lead]
        cmp byte [lead_left], 0
        jne .note
        mov bl, [arp]
        test byte [tick], 1
        jz .note
        mov bl, [bass]
.note:  xor bh, bh
        add bx, bx
        mov ax, [divisors+bx]

.sound: test ax, ax
        jz .off
        cmp ax, [playing]
        je .on
        mov [playing], ax
        out 42h, al
        mov al, ah
        out 42h, al
.on:    in al, 61h
        or al, 3
        out 61h, al
        jmp short .next
.off:   in al, 61h
        and al, 0fch
        out 61h, al

.next:  cmp byte [lead_left], 0
        je .count
        dec byte [lead_left]
.count: inc byte [tick]
        cmp byte [tick], 8
        jb .done
        mov byte [tick], 0
        inc word [step]
        and word [step], SONG_STEPS - 1
.done:  ret

random:
        mov ax, [seed]
        mov dx, 25173
        mul dx
        add ax, 13849
        mov [seed], ax
        ret

; data

title:    db 'NECROASSEMBLER', 0
subtitle: db 'MS-DOS / VGA / PC SPEAKER', 0
goodbye:  db 'necroassembler: one assembler, many CPUs. This one is an 8086.', 13, 10, '$'
message:  db '          NECROASSEMBLER ... a single assembler for the 6502, Z80, Game Boy, 68000, '
          db 'ARM, MIPS, PowerPC and now the 8086 ... this .COM file was built with "necro -t dos" '
          db 'and draws on VGA mode 13h with plain 8086 code ... the plasma, the light on the skull '
          db 'and the glowing eyes are palette tricks, the music is the PC speaker ... '
          db 'press any key to go back to DOS ...', 0

; the logo, from web/logo.svg: d face, c its shaded side, b pins, e eye sockets, a eyes,
; k holes
logo:   db '......dddddd......'
        db '....dddddddddd....'
        db '...dddddddddddd...'
        db 'bbdddddddddddddcbb'
        db '..dddddddddddddc..'
        db 'bbddeeeeddeeeedcbb'
        db '..ddeaaeddeaaedc..'
        db 'bbddeaaeddeaaedcbb'
        db '..ddeeeeddeeeedc..'
        db 'bbddddddkkdddddcbb'
        db '...dddddkkddddc...'
        db '....dddddddddc....'
        db '....dkdkddkdkd....'
        db '....dddddddddd....'

fixed_rgb:
        db 4, 5, 4              ; 0
        db 1, 2, 1              ; holes
        db 1, 1, 1              ; shadow
        db 34, 35, 33           ; pins #8A8F86
        db 46, 44, 38           ; shaded side #B9B39A
        times 9 db 0, 0, 0      ; eye and glow: animated
        db 0, 0, 0              ; text shadow
        db 58, 57, 51           ; text
band_rgb:
        db 3, 7, 4              ; scroller
        db 31, 63, 19           ; its lines and letters

shine:  db 16, 9, 4             ; light on the face band, and one and two bands away

; the song (from examples/psx/cube.s), a 16th note per byte, 0: nothing new
SONG_STEPS equ 64
E1 equ 28
F1 equ 29
G1 equ 31
A1 equ 33
C2 equ 36
F2 equ 41
G2 equ 43
A2 equ 45
C3 equ 48
C4 equ 60
E4 equ 64
F4 equ 65
G4 equ 67
A4 equ 69
B4 equ 71
C5 equ 72
D5 equ 74
E5 equ 76
F5 equ 77
G5 equ 79
A5 equ 81
B5 equ 83
C6 equ 84
KICK  equ 1
SNARE equ 2
HAT   equ 4
K equ KICK
X equ SNARE
O equ HAT

song:   ; bass
        db A1,0,A2,0, A1,0,A2,0, A1,0,A2,0, A1,0,A2,0
        db F1,0,F2,0, F1,0,F2,0, F1,0,F2,0, F1,0,F2,0
        db C2,0,C3,0, C2,0,C3,0, C2,0,C3,0, C2,0,C3,0
        db G1,0,G2,0, G1,0,G2,0, G1,0,G2,0, G1,0,G2,0
        ; arpeggio
        db A4,C5,E5,A5, A4,C5,E5,A5, A4,C5,E5,A5, A4,C5,E5,A5
        db F4,A4,C5,F5, F4,A4,C5,F5, F4,A4,C5,F5, F4,A4,C5,F5
        db C4,E4,G4,C5, C4,E4,G4,C5, C4,E4,G4,C5, C4,E4,G4,C5
        db G4,B4,D5,G5, G4,B4,D5,G5, G4,B4,D5,G5, G4,B4,D5,G5
        ; lead
        db E5,0,0,0, A5,0,0,0, G5,0,E5,0, D5,0,C5,0
        db C5,0,0,0, F5,0,0,0, E5,0,0,0, C5,0,A4,0
        db C5,0,0,0, E5,0,0,0, G5,0,E5,0, C6,0,0,0
        db B5,0,0,0, G5,0,0,0, D5,0,0,0, B4,0,D5,0
        ; drums: K kick, X snare, O hi-hat
        db K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        db K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        db K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        db K,0,O,0, X,0,O,0, K,0,K|O,0, X,0,X,X

; generated: sine (amplitude 31), the plasma and title gradients (VGA 0..63), and the PIT
; divisors (1193182 Hz / frequency) by MIDI note
sine:
        db      0, 1, 2, 2, 3, 4, 5, 5, 6, 7, 8, 8, 9, 10, 10, 11
        db      12, 13, 13, 14, 15, 15, 16, 17, 17, 18, 18, 19, 20, 20, 21, 21
        db      22, 22, 23, 23, 24, 24, 25, 25, 26, 26, 27, 27, 27, 28, 28, 28
        db      29, 29, 29, 29, 30, 30, 30, 30, 30, 31, 31, 31, 31, 31, 31, 31
        db      31, 31, 31, 31, 31, 31, 31, 31, 30, 30, 30, 30, 30, 29, 29, 29
        db      29, 28, 28, 28, 27, 27, 27, 26, 26, 25, 25, 24, 24, 23, 23, 22
        db      22, 21, 21, 20, 20, 19, 18, 18, 17, 17, 16, 15, 15, 14, 13, 13
        db      12, 11, 10, 10, 9, 8, 8, 7, 6, 5, 5, 4, 3, 2, 2, 1
        db      0, -1, -2, -2, -3, -4, -5, -5, -6, -7, -8, -8, -9, -10, -10, -11
        db      -12, -13, -13, -14, -15, -15, -16, -17, -17, -18, -18, -19, -20, -20, -21, -21
        db      -22, -22, -23, -23, -24, -24, -25, -25, -26, -26, -27, -27, -27, -28, -28, -28
        db      -29, -29, -29, -29, -30, -30, -30, -30, -30, -31, -31, -31, -31, -31, -31, -31
        db      -31, -31, -31, -31, -31, -31, -31, -31, -30, -30, -30, -30, -30, -29, -29, -29
        db      -29, -28, -28, -28, -27, -27, -27, -26, -26, -25, -25, -24, -24, -23, -23, -22
        db      -22, -21, -21, -20, -20, -19, -18, -18, -17, -17, -16, -15, -15, -14, -13, -13
        db      -12, -11, -10, -10, -9, -8, -8, -7, -6, -5, -5, -4, -3, -2, -2, -1
plasma_rgb:
        db      7, 11, 15, 6, 12, 15, 6, 13, 15, 6, 14, 15, 6, 14, 15, 6, 15, 15, 5, 16, 15, 5, 17, 15
        db      5, 17, 14, 4, 18, 14, 4, 18, 14, 4, 19, 14, 4, 19, 13, 3, 20, 13, 3, 20, 12, 3, 20, 12
        db      2, 20, 11, 2, 20, 11, 2, 20, 10, 2, 20, 9, 2, 19, 9, 1, 19, 8, 1, 18, 8, 1, 18, 7
        db      1, 17, 7, 1, 17, 6, 1, 16, 6, 1, 15, 5, 1, 14, 5, 1, 14, 4, 1, 13, 4, 1, 12, 4
        db      1, 11, 3, 2, 10, 3, 2, 9, 3, 2, 8, 3, 2, 8, 3, 2, 7, 3, 3, 6, 3, 3, 5, 3
        db      3, 5, 4, 4, 4, 4, 4, 4, 4, 4, 3, 4, 4, 3, 5, 5, 2, 5, 5, 2, 6, 5, 2, 6
        db      6, 2, 7, 6, 2, 7, 6, 2, 8, 6, 2, 9, 6, 3, 9, 7, 3, 10, 7, 4, 10, 7, 4, 11
        db      7, 5, 11, 7, 5, 12, 7, 6, 12, 7, 7, 13, 7, 8, 13, 7, 8, 14, 7, 9, 14, 7, 10, 14
title_rgb:
        db      31, 63, 19, 34, 63, 21, 37, 63, 23, 40, 63, 25, 43, 63, 28, 46, 63, 30, 49, 63, 32, 52, 63, 34
        db      55, 63, 36, 58, 63, 38, 61, 63, 41, 62, 63, 42, 57, 62, 43, 53, 61, 43, 49, 60, 44, 45, 59, 44
        db      40, 58, 45, 36, 56, 46, 32, 55, 46, 28, 54, 47, 24, 53, 47, 19, 52, 48, 19, 53, 46, 20, 54, 43
        db      21, 55, 41, 22, 56, 38, 24, 57, 35, 25, 58, 33, 26, 59, 30, 27, 60, 27, 29, 61, 24, 30, 62, 22
divisors:
        dw      0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        dw      65535, 65535, 65009, 61361, 57917, 54666, 51598, 48702, 45968, 43388, 40953, 38655
        dw      36485, 34437, 32505, 30680, 28958, 27333, 25799, 24351, 22984, 21694, 20477, 19327
        dw      18243, 17219, 16252, 15340, 14479, 13667, 12899, 12175, 11492, 10847, 10238, 9664
        dw      9121, 8609, 8126, 7670, 7240, 6833, 6450, 6088, 5746, 5424, 5119, 4832
        dw      4561, 4305, 4063, 3835, 3620, 3417, 3225, 3044, 2873, 2712, 2560, 2416
        dw      2280, 2152, 2032, 1918, 1810, 1708, 1612, 1522, 1437, 1356, 1280, 1208
        dw      1140, 1076, 1016, 959, 905, 854, 806, 761, 718, 678, 640, 604
        dw      570

; variables
frame:        dw 0
step:         dw 0
seed:         dw 1234h
playing:      dw 0
message_at:   dw message
font:         dw 0, 0
tick:         db 0
bass:         db 0
arp:          db 0
lead:         db 0
lead_left:    db 0
drum:         db 0
column:       db 0
eye:          db 0
fill:         db 0
color:        db 0
row_wave:     db 0
dy2:          dw 0
glyph:        times 8 db 0
scroll_glyph: times 8 db 0
