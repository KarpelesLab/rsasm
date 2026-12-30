 bfextu d0{1:4},d1
 fadd.x fp0,fp1
 pflusha
 move.l 4(za2,zd2.l*2),d0
 move.l ([8,a1],zd3.l,4),d0
 move.l (zpc),d0
 fbeq.w *
 fbne.w *
 fboge.w *
