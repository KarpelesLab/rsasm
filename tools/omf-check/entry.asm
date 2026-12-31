segment _TEXT public class=CODE use16 align=16
group DGROUP _FIRST _DATA STACK
extern respond, far_response
global request
..start:
mov ax,DGROUP
mov ds,ax
mov dx,msg
mov bx,seg msg
mov cx,_DATA
call respond
call far far_response
mov ax,4c00h
int 21h
segment _FIRST class=DATA
db 1
segment _DATA class=DATA align=16
msg db 'Hello$'
request dw msg,msg wrt _DATA,seg respond
segment STACK stack class=STACK align=16
resb 1024
