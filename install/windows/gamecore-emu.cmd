@echo off
rem The emulators of GameCore, at a prompt of an administrator: gamecore-emu list
setlocal
rem session.env says where the games are, in UTF-8. Only administrators read it.
chcp 65001 >nul
for /f "tokens=1* delims==" %%a in ('findstr /b "GAMECORE_" "%ProgramData%\GameCore\session.env"') do set "%%a=%%b"
if not defined GAMECORE_DATA (
  echo Open this prompt as an administrator, then type the same again. 1>&2
  exit /b 1
)
"%~dp0..\..\bin\gamecore.exe" emu %*
