@echo off
setlocal
cd /d "%~dp0"
set "ENV=.models\script-trainer\venv"
set "PY=%ENV%\Scripts\python.exe"
set "PYTHONUTF8=1"
set "PYTHONDONTWRITEBYTECODE=1"
if not exist "%PY%" (
  echo Creating the private Python 3.13 environment...
  python3.13.exe -m venv "%ENV%" || goto :failed
)
"%PY%" -c "from importlib.metadata import version; assert [version(p) for p in ('torch','numpy','opencc','lxml','mwparserfromhell')]==['2.14.1+cu130','2.5.5','1.4.2','6.2.1','0.7.3']" 2>nul
if errorlevel 1 (
  echo Installing the local CUDA training dependencies...
  "%PY%" -m pip install --only-binary=:all: numpy==2.5.5 opencc==1.4.2 lxml==6.2.1 mwparserfromhell==0.7.3 || goto :failed
  "%PY%" -m pip install --only-binary=:all: --index-url https://download.pytorch.org/whl/cu130 torch==2.14.1+cu130 || goto :failed
)
"%PY%" -u training\train.py %*
if errorlevel 1 goto :failed
if "%~1"=="" pause
exit /b 0
:failed
echo Training stopped. Check the message above. Existing checkpoints are kept.
if "%~1"=="" pause
exit /b 1
