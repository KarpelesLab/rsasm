segment code use32 class=CODE
global _myfunc
export _myfunc MyFunction 7
extern _api1,_api2,_api3
import _api1 kernel32.dll GetLastError
import _api2 MyLib 55
import _api3 Fancy
..start:
_myfunc:
    call _api1
    call _api2
    jmp _api3
