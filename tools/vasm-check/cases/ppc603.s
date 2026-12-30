 addi 3,4,-5
 lwz 6,12(4)
 blr
top: nop
 beq+ fwd
 beq- top
fwd: blr
 bne+ top
 bne- fwd
 beqlr+
 beqctr-
