; The display buffer occupies physical memory, outside the loaded image.
segment code class=CODE use16
..start:
    mov ax,video
    mov bx,seg video_ptr
    mov cx,video_ptr
    mov dx,screen
    mov ax,4c00h
    int 21h

segment video class=DATA absolute=0xb800 overlay=VRAM
screen resb 16
video_ptr resw 1

segment stack stack class=STACK align=16
    resb 1024
