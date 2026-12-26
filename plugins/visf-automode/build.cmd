@echo off
setlocal
if defined VISF_VCVARS (call "%VISF_VCVARS%" >nul) else call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul
if not defined VISE_SDK_INCLUDE set "VISE_SDK_INCLUDE=%~dp0..\..\reference\vise-0.9.10\sdk\include"
cd /d "%~dp0"
if not exist build mkdir build
cl /nologo /std:c++20 /EHsc /O2 /MT /LD /W4 /permissive- /utf-8 /I "%VISE_SDK_INCLUDE%" src\main.cpp /Fo:build\ /Fe:build\visf-automode.asi user32.lib || exit /b 1
