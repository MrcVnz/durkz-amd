@echo off
rem Durkz-AMD: doble clic para jugar sin launcher (pide la carpeta del juego la primera vez).
call "%~dp0scripts\START_PACKAGE.cmd" es play
exit /b %ERRORLEVEL%
