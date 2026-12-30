 moveq #7,d0
 move.l d0,(a0)+
 rts
 machine mc68020
 extb.l d1
 fpu 3
 fadd.x fp0,fp1
 machine 68851
 pmove tc,(a1)
 machine 68000
 fnop
 fpu
 fnop
 fpu 0
 machine 68040
 fnop
