; Sprites: six ghosts bouncing around the screen, animated over four frames, double buffered.
; The VGA has no hardware sprites: the CPU draws them into a back buffer in main memory, skipping
; the transparent pixels, copies the finished frame to the screen after the vertical retrace
; (port 3DAh) and starts again from a clean copy of the background. Esc returns to DOS.
;
;   necro -t dos -o sprites.com examples/dos/sprites.s

        bits 16
        cpu 8086
        org 100h

; Consoles overlay sprites on the picture as it is sent to the TV; the PC's video cards only show
; their memory. A "software sprite" is therefore just pixels written into the framebuffer, and
; moving one means repairing what was under it. The simplest way to do that without flicker:
;
;   1. copy the background (64000 bytes, kept in its own segment) into a back buffer,
;   2. draw every sprite into the back buffer, with colour '.' left out (transparency),
;   3. wait for the vertical retrace, then copy the back buffer to A000:0000 in one go.
;
; The screen never shows a half-drawn frame because nothing is drawn on it, only copied. A .COM
; program owns all free conventional memory, so the two 64 KiB buffers simply go in the next two
; segments after the program's. (Faster games used "mode X", unchained VGA memory with several
; pages, and flipped between them with the CRTC start address: see scroll.s.)

GHOSTS  equ 6
SIZE    equ 32                  ; 16x16 pixels drawn twice as large

C_PUPIL equ 1
C_WHITE equ 15
C_TILE1 equ 16
C_TILE2 equ 17
C_TEXT  equ 18
C_SHADE equ 19

start:
        cld
        ; the buffers: the program's segment + 1000h and + 2000h (each 64 KiB further on). The
        ; PSP's word at offset 2 is the first segment past our memory: check they fit.
        mov ax, cs
        add ax, 1000h
        mov [back], ax
        add ax, 1000h
        mov [bg], ax
        add ax, 1000h
        cmp ax, [2]
        jbe .memory
        mov dx, no_memory
        mov ah, 9
        int 21h
        mov ax, 4c01h
        int 21h

.memory:
        mov ax, 1130h           ; ES:BP = the BIOS 8x8 font
        mov bh, 3
        int 10h
        mov [font], bp
        mov [font+2], es
        mov ax, 13h             ; VGA 320x200, 256 colours
        int 10h

        mov al, 0               ; the palette: colours 0-19
        mov si, palette
        mov cx, 20
        call set_palette

        mov es, [bg]            ; draw the background once, in its own buffer
        call draw_background

main:
        ; 1. a clean background in the back buffer
        mov es, [back]
        mov ds, [bg]
        xor si, si
        xor di, di
        mov cx, 32000
        rep movsw
        push cs
        pop ds

        ; 2. move and draw the ghosts (ES is still the back buffer)
        xor bx, bx              ; BX = ghost * 2
.ghost: call move_ghost
        mov ax, [y+bx]          ; DI = y*320 + x
        mov cl, 6
        shl ax, cl
        mov di, ax
        shl ax, 1
        shl ax, 1
        add di, ax
        add di, [x+bx]
        mov ax, [frame]         ; the animation frame: changes every 8 screen frames, each
        mov cl, 3               ; ghost a little out of step with the others
        shr ax, cl
        add al, bl
        and ax, 3
        mov cx, 48              ; 3 rows of 16 bytes for each skirt
        mul cx
        add ax, skirts
        push ax
        mov dl, [colors+bx]
        mov si, body            ; the top 13 rows are the same in every frame
        mov cx, 13
        call draw_rows
        pop si                  ; the bottom 3 rows (the skirt) make the animation
        mov cx, 3
        call draw_rows
        add bx, 2
        cmp bx, GHOSTS*2
        jb .ghost

        ; 3. wait for the retrace and show the finished frame
        call wait_retrace
        mov ax, 0a000h
        mov es, ax
        mov ds, [back]
        xor si, si
        xor di, di
        mov cx, 32000
        rep movsw
        push cs
        pop ds

        inc word [frame]
        call check_esc
        jmp main

; Esc (scan code 1) quits: back to text mode and to DOS
check_esc:
        mov ah, 1               ; INT 16h AH=1: is a key waiting?
        int 16h
        jz .no
        mov ah, 0               ; take it
        int 16h
        cmp ah, 1
        jne .no
        mov ax, 3
        int 10h
        mov ax, 4c00h
        int 21h
.no:    ret

; Input status 1 (3DAh) bit 3 is set while the beam returns to the top of the screen, 70 times a
; second in mode 13h. Wait for the end of the current one first, so that every frame waits for a
; whole new retrace.
wait_retrace:
        mov dx, 3dah
.in:    in al, dx
        test al, 8
        jnz .in
.out:   in al, dx
        test al, 8
        jz .out
        ret

; BX = ghost * 2: move by (dx, dy) and bounce off the edges
move_ghost:
        mov ax, [x+bx]
        add ax, [dx_+bx]
        cmp ax, 320-SIZE
        jbe .x_ok               ; unsigned: also catches x < 0
        neg word [dx_+bx]
        mov ax, [x+bx]
.x_ok:  mov [x+bx], ax
        mov ax, [y+bx]
        add ax, [dy+bx]
        cmp ax, 200-SIZE
        jbe .y_ok
        neg word [dy+bx]
        mov ax, [y+bx]
.y_ok:  mov [y+bx], ax
        ret

; SI = rows of 16 characters, CX = rows, DI = where in ES, DL = the body colour. Each character
; is a 2x2 block: 'b' body, 'w' white, 'p' pupil, '.' transparent (nothing written, so the
; background shows through).
draw_rows:
.row:   push cx
        mov cx, 16
.pixel: lodsb
        cmp al, '.'
        je .next
        mov ah, dl
        cmp al, 'b'
        je .put
        mov ah, C_WHITE
        cmp al, 'w'
        je .put
        mov ah, C_PUPIL
.put:   mov al, ah
        mov [es:di], ax
        mov [es:di+320], ax
.next:  add di, 2
        loop .pixel
        add di, 640 - SIZE
        pop cx
        loop .row
        ret

; ---------------------------------------------------------------------------------------------
; the background, drawn once: a checkerboard of 20x20 tiles and a title

draw_background:
        xor di, di
        xor dx, dx              ; y
.row:   xor cx, cx              ; x
.col:   mov ax, cx
        mov bl, 20
        div bl
        mov bh, al              ; x / 20
        mov ax, dx
        div bl                  ; y / 20
        xor al, bh
        and al, 1
        add al, C_TILE1
        stosb
        inc cx
        cmp cx, 320
        jb .col
        inc dx
        cmp dx, 200
        jb .row

        mov si, title
        mov di, 4*320 + (320 - 16*8)/2
        call draw_text
        mov si, subtitle
        mov di, 188*320 + (320 - 33*8)/2
        ; fall through

; SI = zero-terminated string, DI = top left: 8x8 characters from the BIOS font, with a shadow
draw_text:
        push di
        add di, 321
        mov byte [color], C_SHADE
        push si
        call .string
        pop si
        pop di
        mov byte [color], C_TEXT
.string:
        lodsb
        test al, al
        jz .done
        push si
        push ds
        xor ah, ah              ; the glyph: 8 bytes, one a row, bit 7 = the left pixel
        mov cl, 3
        shl ax, cl
        mov bl, [color]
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
        jmp short .string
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
        db 0, 0, 0              ; 0
        db 8, 10, 52            ; 1 pupils
        db 63, 8, 8             ; 2 red ghost
        db 63, 34, 50           ; 3 pink ghost
        db 4, 56, 63            ; 4 cyan ghost
        db 63, 38, 8            ; 5 orange ghost
        db 40, 20, 63           ; 6 purple ghost
        db 16, 56, 16           ; 7 green ghost
        times 7 db 0, 0, 0      ; 8-14 unused
        db 63, 63, 63           ; 15 eye whites
        db 6, 6, 18             ; 16 tile, dark
        db 10, 10, 26           ; 17 tile, light
        db 63, 58, 30           ; 18 text
        db 0, 0, 0              ; 19 text shadow

; the sprite: 16x16, top 13 rows shared by all frames
body:
        db "......bbbb......"
        db "....bbbbbbbb...."
        db "...bbbbbbbbbb..."
        db "..bbbbbbbbbbbb.."
        db ".bbwwwbbbbwwwbb."
        db ".bwwwwwbbwwwwwb."
        db ".bwwppwbbwwppwb."
        db ".bwwppwbbwwppwb."
        db ".bbwwwbbbbwwwbb."
        db "bbbbbbbbbbbbbbbb"
        db "bbbbbbbbbbbbbbbb"
        db "bbbbbbbbbbbbbbbb"
        db "bbbbbbbbbbbbbbbb"
; the four frames of the skirt: the wave moves two pixels a frame
skirts:
        db "bbbbbbbbbbbbbbbb"      ; frame 0
        db "bbbbbb..bbbbbb.."
        db "bbbb....bbbb...."
        db "bbbbbbbbbbbbbbbb"      ; frame 1
        db "bbbb..bbbbbb..bb"
        db "bb....bbbb....bb"
        db "bbbbbbbbbbbbbbbb"      ; frame 2
        db "bb..bbbbbb..bbbb"
        db "....bbbb....bbbb"
        db "bbbbbbbbbbbbbbbb"      ; frame 3
        db "..bbbbbb..bbbbbb"
        db "..bbbb....bbbb.."

; each ghost: position, speed, colour
x       dw 10, 100, 200, 260, 40, 150
y       dw 20, 120, 40, 150, 150, 70
dx_     dw 1, -2, 2, -1, 2, -1
dy      dw 1, 1, -1, -2, -1, 2
colors  db 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0

title     db "SOFTWARE SPRITES", 0
subtitle  db "DRAWN BY THE CPU, DOUBLE BUFFERED", 0
no_memory db "Not enough memory.", 13, 10, "$"

font    dd 0
back    dw 0
bg      dw 0
frame   dw 0
color   db 0
