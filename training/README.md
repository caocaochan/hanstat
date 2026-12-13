# Local character conversion training

Assumes Windows, python3.13.exe, NVIDIA CUDA, and the JJWXC/Broken and Readmoo EPUBs under %USERPROFILE%\Downloads\Backups.

Double-click Train-Converter.bat to start or resume. To pause, double-click Pause-Converter.bat and wait for **Safe to shut down** in the training window. Closing the window or losing power discards work since the last completed save. Initial dependency installation may need to finish before the pause request takes effect.

The private .models\script-trainer folder holds the environment, partial Wikimedia downloads, local book text encoded as arrays, and model weights. Keep it private. The book inventory and author splits freeze on first use. Readmoo\Simplified is excluded. Partial downloads resume and are SHA-256 checked. Preparation resumes by book and by 5,000-article shard, replaying the XML prefix. Training saves every 60 seconds at batch boundaries, on pause and at validation. The last three checkpoints are retained.

The default run pretrains on filtered Chinese Wikipedia then samples 40% JJWXC, 40% Readmoo and 20% Wikipedia. The full\model.pt file is a PyTorch classifier with vocabulary and candidate tables. It needs evaluation and export before reader integration. The full\test.json report compares reconstruction of held-out originals against OpenCC, using synthetic inputs. It does not measure human-verified one-way accuracy.

Optional separate runs from the project directory use Train-Converter.bat --mode books or Train-Converter.bat --mode smoke. Resume with the same arguments. The smoke run is a short GPU diagnostic only.

Wikipedia source: [Chinese Wikipedia contributors, December 2026](https://dumps.wikimedia.org/other/mediawiki_content_current/zhwiki/2026-12-01/xml/bzip2/), [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Article markup is stripped and paragraphs are filtered by script. OpenCC 1.4.2 provides candidate tables and synthetic inputs.
