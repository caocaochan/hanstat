@echo off
setlocal
cd /d "%~dp0"
if not exist ".models\script-trainer" exit /b 0
echo pause>".models\script-trainer\pause.request"
echo Pause requested. Wait for the trainer to say "Safe to shut down".
