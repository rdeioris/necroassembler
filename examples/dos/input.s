; Input: our own INT 9 keyboard handler reading port 60h, with any number of keys held at once.
; Hooks IRQ 1 (INT 9), keeps a pressed/released table of all 128 scan codes, lights a keycap on
; screen for each key held and moves a block with the arrows (Shift: faster, Ctrl: leave a
; trail, Space: change colour, Enter: clear). Esc puts the old handler back and returns to DOS.
;
;   necro -t dos -o input.com examples/dos/input.s

        bits 16
        cpu 8086
        org 100h

; The keyboard sends a byte for every key that goes down (its scan code, e.g. 4Dh for the right
; arrow) and another when it comes up (the same code + 80h). The keyboard controller raises
; IRQ 1, which the PIC turns into INT 9, and the byte waits in port 60h. The BIOS's own handler
; turns the codes into characters for INT 16h, which is fine for typing but cannot say which keys
; are being held at this moment: a game replaces it. Keys added by the AT's enhanced keyboard
; (the separate arrows, right Ctrl...) arrive as E0h followed by a code; the code alone is the
; same as the numeric keypad's key, which is good enough here.

C_BLACK  equ 0
C_FIELD  equ 1
C_BORDER equ 2
C_CAPOFF equ 3
C_CAPON  equ 4
C_TEXT   equ 5
C_DIM    equ 6
C_PLAYER equ 16                 ; 8 colours

FIELD_X  equ 8
FIELD_Y  equ 20
FIELD_W  equ 304
FIELD_H  equ 108
SIZE     equ 12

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
        mov cx, 24
        call set_palette
        mov ax, 0a000h
        mov es, ax

        ; INT 21h AH=35h gives the current handler of a vector in ES:BX, AH=25h sets DS:DX as
        ; the new one (DOS does the two writes to the vector table with interrupts off)
        push es
        mov ax, 3509h
        int 21h
        mov [old_int9], bx
        mov [old_int9+2], es
        pop es
        mov dx, int9
        mov ax, 2509h
        int 21h

        call draw_screen

main:
        call wait_retrace
        call move_player
        call draw_keys
        call show_code
        cmp byte [keys+01h], 0  ; Esc
        je main

        ; put the BIOS's handler back before leaving: the vector would otherwise point into
        ; memory DOS is about to give to the next program
        push ds
        lds dx, [old_int9]
        mov ax, 2509h
        int 21h
        pop ds
.flush: mov ah, 1               ; and empty the BIOS's key buffer
        int 16h
        jz .done
        mov ah, 0
        int 16h
        jmp short .flush
.done:  mov ax, 3
        int 10h
        mov ax, 4c00h
        int 21h

; ---------------------------------------------------------------------------------------------
; the interrupt handler: runs for every byte the keyboard sends, whatever the program is doing

int9:
        push ax
        push bx
        push ds
        push cs                 ; DS is anything in an interrupt: use our own segment
        pop ds
        in al, 60h              ; the scan code
        mov [code], al
        cmp al, 0e0h            ; the prefix of the enhanced keys: remember it, nothing else
        je .prefix
        mov bl, al
        and bx, 7fh             ; key number 0-127
        cmp byte [prefix], 0    ; E0 2Ah / E0 36h are fake Shifts sent with the arrows when
        je .key                 ; NumLock is on: ignore them
        cmp bl, 2ah
        je .clear
        cmp bl, 36h
        je .clear
.key:   mov ah, 1               ; bit 7 clear: pressed
        test al, 80h
        jz .store
        mov ah, 0               ; set: released
.store: mov [keys+bx], ah
.clear: mov byte [prefix], 0
        jmp short .ack
.prefix:
        mov byte [prefix], 1
.ack:   ; The PC/XT needs bit 7 of port 61h pulsed to accept the next byte; AT keyboard
        ; controllers do not, and the pulse is harmless there.
        in al, 61h
        mov ah, al
        or al, 80h
        out 61h, al
        mov al, ah
        out 61h, al
        mov al, 20h             ; end of interrupt to the PIC, or IRQ 1 never comes again
        out 20h, al
        pop ds
        pop bx
        pop ax
        iret

; ---------------------------------------------------------------------------------------------
; the game side: it only ever looks at the table

move_player:
        cmp byte [keys+1ch], 0  ; Enter: clear the field
        je .no_clear
        call clear_field
.no_clear:
        mov al, [keys+39h]      ; Space: next colour, once per press
        cmp al, [space_was]
        mov [space_was], al
        je .same
        test al, al
        jz .same
        inc byte [player_color]
        and byte [player_color], 7
.same:  cmp byte [keys+1dh], 0  ; Ctrl held: leave the old block where it is
        jne .moved
        mov di, [player]        ; otherwise rub it out
        mov al, C_FIELD
        call draw_block
.moved: mov cx, 2               ; speed: 2, or 4 with either Shift
        mov al, [keys+2ah]
        or al, [keys+36h]
        jz .speed
        mov cx, 4
.speed: mov ax, [px]
        cmp byte [keys+4bh], 0  ; left
        je .r
        sub ax, cx
.r:     cmp byte [keys+4dh], 0  ; right
        je .x
        add ax, cx
.x:     cmp ax, FIELD_X+2       ; keep it inside the field
        jge .x1
        mov ax, FIELD_X+2
.x1:    cmp ax, FIELD_X+FIELD_W-SIZE-2
        jle .x2
        mov ax, FIELD_X+FIELD_W-SIZE-2
.x2:    mov [px], ax
        mov ax, [py]
        cmp byte [keys+48h], 0  ; up
        je .d
        sub ax, cx
.d:     cmp byte [keys+50h], 0  ; down
        je .y
        add ax, cx
.y:     cmp ax, FIELD_Y+2
        jge .y1
        mov ax, FIELD_Y+2
.y1:    cmp ax, FIELD_Y+FIELD_H-SIZE-2
        jle .y2
        mov ax, FIELD_Y+FIELD_H-SIZE-2
.y2:    mov [py], ax
        call row_offset
        add di, [px]
        mov [player], di
        mov al, [player_color]
        add al, C_PLAYER
        ; fall through

; DI = top left, AL = colour: a SIZE x SIZE block
draw_block:
        mov dx, SIZE
.row:   mov cx, SIZE
        rep stosb
        add di, 320-SIZE
        dec dx
        jnz .row
        ret

clear_field:
        mov di, (FIELD_Y+2)*320 + FIELD_X+2
        mov dx, FIELD_H-4
        mov cx, FIELD_W-4
        mov al, C_FIELD
        jmp fill_rect

; the keycaps: filled bright while their key is down
draw_keys:
        mov si, caps
.cap:   mov bl, [si]            ; scan code, 0 = end
        test bl, bl
        jz .done
        xor bh, bh
        mov al, C_CAPOFF        ; AL = the cap, AH = the label
        mov ah, C_DIM
        cmp byte [keys+bx], 0
        je .draw
        mov al, C_CAPON
        mov ah, C_BLACK
.draw:  mov di, [si+1]          ; position
        mov cl, [si+3]          ; width
        xor ch, ch
        mov dx, 16
        push di
        push cx
        push ax
        call fill_rect
        pop ax
        pop cx
        pop di
        add si, 4               ; the label
        push si
        mov bx, si              ; centred: x + (width - length * 8) / 2
.len:   cmp byte [bx], 0
        je .len_done
        inc bx
        sub cx, 8
        jmp short .len
.len_done:
        shr cx, 1
        add di, cx
        add di, 4*320
        mov bl, ah
        call draw_string
        pop si
.skip:  lodsb                   ; past the label
        test al, al
        jnz .skip
        jmp short .cap
.done:  ret

; "PORT 60H: xx", the last byte the handler read
show_code:
        mov al, [code]
        mov ah, al
        mov cl, 4
        shr al, cl
        and ah, 0fh
        mov bx, hex
        xlat
        xchg al, ah
        xlat
        mov [code_text+10], ah
        mov [code_text+11], al
        mov di, 188*320 + 8
        mov cx, 12*8
        mov dx, 8
        mov al, C_BLACK
        push di
        call fill_rect
        pop di
        mov si, code_text
        mov bl, C_TEXT
        jmp draw_string

; ---------------------------------------------------------------------------------------------
; drawing

draw_screen:
        mov di, 4*320 + (320 - 32*8)/2
        mov si, title
        mov bl, C_TEXT
        call draw_string
        mov di, FIELD_Y*320 + FIELD_X
        mov cx, FIELD_W
        mov dx, FIELD_H
        mov al, C_BORDER
        call fill_rect
        call clear_field
        mov di, 188*320 + 320-8-9*8
        mov si, help
        mov bl, C_DIM
        jmp draw_string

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

wait_retrace:
        mov dx, 3dah
.in:    in al, dx
        test al, 8
        jnz .in
.out:   in al, dx
        test al, 8
        jz .out
        ret

; AX = y -> DI = y * 320
row_offset:
        mov cl, 6
        shl ax, cl
        mov di, ax
        shl ax, 1
        shl ax, 1
        add di, ax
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

palette:
        db 0, 0, 0              ; 0 black
        db 4, 6, 14             ; 1 field
        db 20, 24, 44           ; 2 its border
        db 14, 16, 26           ; 3 key up
        db 63, 52, 10           ; 4 key down
        db 63, 63, 63           ; 5 text
        db 34, 36, 46           ; 6 dim text
        times 9 db 0, 0, 0
        db 63, 20, 20,  63, 44, 10,  60, 60, 16,  20, 60, 20  ; 16-23 the block
        db 16, 56, 63,  30, 30, 63,  50, 24, 63,  63, 30, 50

; keycaps: scan code, position (y * 320 + x), width, label
caps:
        db 48h
        dw 136*320 + 52
        db 28, 18h, 0           ; up arrow
        db 4bh
        dw 156*320 + 20
        db 28, 1bh, 0           ; left
        db 50h
        dw 156*320 + 52
        db 28, 19h, 0           ; down
        db 4dh
        dw 156*320 + 84
        db 28, 1ah, 0           ; right
        db 1dh
        dw 136*320 + 124
        db 44, "CTRL", 0
        db 2ah
        dw 136*320 + 172
        db 52, "SHIFT", 0
        db 1ch
        dw 136*320 + 228
        db 52, "ENTER", 0
        db 39h
        dw 156*320 + 124
        db 156, "SPACE", 0
        db 0

title     db "INT 9 KEYBOARD HANDLER, PORT 60H", 0
help      db "ESC QUITS", 0
code_text db "PORT 60H: 00", 0
hex       db "0123456789ABCDEF"

font         dd 0
old_int9     dd 0
px           dw 150
py           dw 70
player       dw 70*320 + 150
player_color db 0
space_was    db 0
code         db 0
prefix       db 0
keys         times 128 db 0
