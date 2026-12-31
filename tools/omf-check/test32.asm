segment _TEXT use32 class=CODE align=16
..start:
mov eax,v
call doit
ret
extern doit
segment _DATA use32 class=DATA align=16
v dd doit
