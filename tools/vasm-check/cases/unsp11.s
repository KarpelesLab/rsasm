  ld r2,#0x1234
  mul.us r1,r2
  mac r1,r2,3
  add r1,r2,(0x1234)
  add (0x1234),r1,r2
  add r1,r2 asr 4
  ld pc,#1
  add r2,r4
  adc r2,r4
  sub r2,r4
  sbc r2,r4
  cmp r2,r4
  neg r2,r4
  xor r2,r4
  ld r2,r4
  or r2,r4
  and r2,r4
  test r2,r4
  ld r1,(r1)
  ld r1,(r1--)
  ld r1,(r1++)
  ld r1,(++r2)
  ld r1,(bp+63)
  ld r1,(63)
  ld r1,(64)
  add r1,r2 asr 3
  add r1,r2 lsl 3
  add r1,r2 lsr 3
  add r1,r2 rol 3
  add r1,r2 ror 3
  jb target0
  nop
target0:
  jae target1
  nop
target1:
  jge target2
  nop
target2:
  jl target3
  nop
target3:
  jne target4
  nop
target4:
  je target5
  nop
target5:
  jpl target6
  nop
target6:
  jmi target7
  nop
target7:
  jbe target8
  nop
target8:
  ja target9
  nop
target9:
  jle target10
  nop
target10:
  jg target11
  nop
target11:
  jvc target12
  nop
target12:
  jvs target13
  nop
target13:
  jmp target14
  nop
target14:
