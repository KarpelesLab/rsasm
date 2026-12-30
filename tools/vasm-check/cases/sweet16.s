  set 3,0x1234
  ld @1
  ldd @2
  std @3
  pop @4
  stp @5
  popd @6
  cpr 7
  inr 8
  dcr 9
  br done-loop
loop:
  sub 1
  bnz loop-done
done:
  rtn
