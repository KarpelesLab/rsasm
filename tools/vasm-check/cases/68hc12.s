        org $4000
start:  ldx #$1000
        ldy #$2000
        ldaa 15,x
        ldab -17,y
        ldd 256,sp
        staa 1,x+
        stab 2,-y
        ldd [d,x]
        std [32,y]
        pshd
        puld
        tfr x,sp
        xgdx
        sex b,d
        movb #$12,1,x
        movw 3,x,4,y
        movw $1234,$5678
        call $5000,$10
        call 1,x,2
        bset $20,$80
        brclr 3,y,$40,start
        dbne x,start
        lbne start
        trap $40
        rtc
