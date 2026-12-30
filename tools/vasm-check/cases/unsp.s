  nop
  retf
  reti
  int off
  int irq
  int fiq
  int fiq,irq
  irq on
  fiq off
  fir_mov on
  ld r1,r2
  ld r1,#3
  ld r1,#0x1234
  ld r1,(0x34)
  ld r1,(0x1234)
  ld r1,(bp+3)
  ld r1,(r3++)
  st r1,(0x1234)
  add r1,r2
  add r1,r2,#0x1234
  add r1,r2 lsl 2
  push r1,r4,(sp)
  pop r1,r4,(sp)
  mul r1,r2
  call 0x321234
  goto 0x123456
  jmp done
  nop
done:
  retf
