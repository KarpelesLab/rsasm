  addqmod #1,r2
  subqmod #32,r4
  sat16s r3
  sat32s r2
  load (r14+1),r2
  store r3,(r15+r4)
  loadw (r5),r6
  cmpq #-16,r31
