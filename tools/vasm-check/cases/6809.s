start:  pshs cc,d,dp,x,y,u,pc
        tfr d,x
        exg a,b
        lda ,x
        lda -16,s
        lda 17,u
        lda 128,y
        ldb [d,x]
        ldd [,y++]
        ldu ,--s
        stx [$1234]
        leay start,pcr
        lbsr next
        lbeq start
next:   puls cc,d,dp,x,y,u,pc
