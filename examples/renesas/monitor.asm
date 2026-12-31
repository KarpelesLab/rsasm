        .EXTBIT ready
        .CSEG
        SET1 ready
        MOV1 CY, ready
        MOV A, #BITPOS(ready)
        MOVW AX, #LOWW(DATAPOS(ready))
