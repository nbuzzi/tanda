@rem The same for Windows, from "x64 Native Tools Command Prompt". The library gets the same name, so that the programs need no change.
@cd /d %~dp0 && cl /nologo /std:c11 /W3 /O2 /MT /LD /D_CRT_SECURE_NO_WARNINGS /Fo%1\ /Fe:%1\libengine.so engine.c
