start:
  mov #0x1234,r0
  mov @#0x1234,r0
  mov (r1)+,-(sp)
  mov @(r1)+,@-(sp)
  mov 4(r3),@6(r4)
  xor r2,r3
  fadd r2
  fsub r2
  fmul r2
  fdiv r2
  sob r3,start
  rts pc
  mov r2,r4
  movb r2,r4
  cmp r2,r4
  cmpb r2,r4
  bit r2,r4
  bitb r2,r4
  bic r2,r4
  bicb r2,r4
  bis r2,r4
  bisb r2,r4
  add r2,r4
  sub r2,r4
  swab r4
  clr r4
  clrb r4
  com r4
  comb r4
  inc r4
  incb r4
  dec r4
  decb r4
  neg r4
  negb r4
  adc r4
  adcb r4
  sbc r4
  sbcb r4
  tst r4
  tstb r4
  ror r4
  rorb r4
  rol r4
  rolb r4
  asr r4
  asrb r4
  asl r4
  aslb r4
  sxt r4
  halt
  wait
  rti
  bpt
  iot
  reset
  rtt
  nop
  clc
  clv
  clz
  cln
  ccc
  sec
  sev
  sez
  sen
  scc
  jmp (r4)
  jsr r5,(r4)
  emt 33
  trap 105
  br target0
  nop
target0:
  bne target1
  nop
target1:
  beq target2
  nop
target2:
  bge target3
  nop
target3:
  blt target4
  nop
target4:
  bgt target5
  nop
target5:
  ble target6
  nop
target6:
  bpl target7
  nop
target7:
  bmi target8
  nop
target8:
  bhi target9
  nop
target9:
  blos target10
  nop
target10:
  bvc target11
  nop
target11:
  bvs target12
  nop
target12:
  bcc target13
  nop
target13:
  bcs target14
  nop
target14:
  bhis target15
  nop
target15:
  blo target16
  nop
target16:
  mfpi r4
  mtpi r4
  mfpd r4
  mtpd r4
