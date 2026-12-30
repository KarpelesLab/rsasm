start:
    lda $12
    lda $2010
    sxy
    sax
    st0 #1
    st1 #2
    st2 #3
    tma #$20
    tam #$80
    csl
    csh
    cla
    clx
    cly
    set
    tst #$80,$2020,x
    bsr start
    tii $1234,$5678,5
    tia $abcd,$3456,$10
