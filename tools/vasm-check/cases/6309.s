        ldq #$12345678
        stq $1234
        ldw #$0102
        tfr w,v
        addr x,d
        tfm x+,y+
        tfm x-,y-
        aim #$80,1,x
        tim #1,$42
        band a,1,2,$11
        lde ,w++
        ldf [,--w]
        lda e,x
        ldb f,y
        divd #$12
        muld #$1234
        pshsw
        pulsw
        sexw
