segment _TEXT public class=CODE use16 align=16
global respond, far_response
extern request
respond: mov ax,request
ret
far_response: retf
