; PLATFORM dos
; DRIVER dosbox
; EXPECT $00 00 00 06 EF A5 F0 03 40 23 C0
; EXPECT $0A 60 EA 00 00 8E 06 F2 FF FE FF
; EXPECT $14 33 44 55 66 22 11 22 33 44 77 77 05
; EXPECT $20 06 99 42 37 01 00 01 07 05
;
; DOSBox runs the program; the results go to RESULT.BIN, and the EXPECT offsets are in that file.

        bits 16
        cpu 8086
        org 100h

start:
        cld
        mov di, res

        ; arithmetic and logic
        mov ax, 1234h
        add ax, 0edcch          ; 0000, carry
        stosw
        adc al, 5               ; 6
        stosb
        mov bx, 00ffh
        sub bl, 10h
        mov al, bl              ; EF
        stosb
        mov ax, 0f0fh
        and ax, 0ff00h
        or al, 0a5h
        xor ah, 0ffh            ; F0A5
        stosw

        ; shifts
        mov al, 81h
        rol al, 1               ; 03
        stosb
        mov cl, 4
        mov ax, 1234h
        shl ax, cl              ; 2340
        stosw
        mov al, 80h
        sar al, 1               ; C0
        stosb

        ; multiplication and division
        mov ax, 300
        mov bx, 200
        mul bx                  ; DX:AX = 60000
        stosw
        mov ax, dx
        stosw
        mov ax, 1000
        mov bl, 7
        div bl                  ; 142 remainder 6
        stosw
        mov ax, -100
        cwd
        mov cx, 7
        idiv cx                 ; -14 remainder -2
        stosw
        mov ax, dx
        stosw

        ; addressing modes
        mov bx, table
        mov si, 2
        mov al, [bx+si]
        mov ah, [bx+si+1]
        stosw
        mov bp, table           ; SS is the same segment in a .COM program
        mov ax, [bp+4]
        stosw
        mov al, 1
        xlatb
        stosb

        ; string instructions
        mov si, table
        mov cx, 4
        rep movsb
        mov al, 77h
        mov cx, 2
        rep stosb
        push di
        mov di, table
        mov al, 55h
        mov cx, 8
        repne scasb             ; stops after the 5th byte
        mov ax, di
        sub ax, table
        pop di
        stosb

        ; near call, far call through a pointer, software interrupt
        call sum3
        stosb
        mov [farptr+2], cs
        call far [farptr]
        stosb
        xor ax, ax
        mov es, ax
        mov word [es:60h*4], handler
        mov [es:60h*4+2], cs
        push cs
        pop es
        int 60h
        stosb

        ; loops and conditional jumps
        mov cx, 10
        xor ax, ax
.sum:   add ax, cx
        loop .sum               ; 55
        stosb
        mov al, 5
        cmp al, 7
        jl .less
        mov al, 0
        jmp short .store
.less:  mov al, 1
.store: stosb

        mov ax, $$              ; the start of the program
        stosw
        mov al, 57
        aam                     ; AH = 5, AL = 7
        stosw

        ; RESULT.BIN
        mov ah, 3ch
        xor cx, cx
        mov dx, filename
        int 21h
        jc .exit
        mov bx, ax
        mov ah, 40h
        mov cx, di
        sub cx, res
        mov dx, res
        int 21h
        mov ah, 3eh
        int 21h
.exit:  mov ax, 4c00h
        int 21h

sum3:   mov ax, 1
        add ax, 2
        add ax, 3
        ret

far_proc:
        mov al, 99h
        retf

handler:
        mov al, 42h
        iret

farptr:   dw far_proc, 0
table:    db 11h, 22h, 33h, 44h, 55h, 66h, 77h, 88h
filename: db 'RESULT.BIN', 0
res:
