    map
    eom
    lda [$20],z
    sta [$23],z
    ldq $1234
    stq $23
    adcq $2456
    sbcq $34
    andq $44
    inq
    deq
    aslq
    ldq ($32),z
    ldq [$34],z
    stq ($56)
    stq [$78]
