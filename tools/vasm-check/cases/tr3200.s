  sleep
  ret
  rfi
  add %r7,%r6,%r5
  mov %r10,%sp
  store %r1,1024,%r7
  storeb 0xff0b0000,%r10
  and %r1,%r2,8192
  mov %r12,0x12345678
