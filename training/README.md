# Local character conversion training

Assumes Windows, python3.13.exe, NVIDIA CUDA, and the JJWXC/Broken and Readmoo EPUBs under %USERPROFILE%\Downloads\Backups.

Double-click Train-Converter.bat to start or resume. To pause, double-click Pause-Converter.bat and wait for **Safe to shut down** in the training window. Closing the window or losing power discards work since the last completed save. Initial dependency installation may need to finish before the pause request takes effect.

The private .models\script-trainer folder holds the environment, partial Wikimedia downloads, local book text encoded as arrays, and model weights. Keep it private. The book inventory and author splits freeze on first use. Readmoo\Simplified is excluded. Partial downloads resume and are SHA-256 checked. Preparation resumes by book and by 5,000-article shard, replaying the XML prefix. Training saves every 60 seconds at batch boundaries, on pause and at validation. The last three checkpoints are retained.

The default run pretrains on filtered Chinese Wikipedia then samples 40% JJWXC, 40% Readmoo and 20% Wikipedia. The full\model.pt file is a PyTorch classifier with vocabulary and candidate tables. It needs evaluation and export before reader integration. The full\test.json report compares reconstruction of held-out originals against OpenCC, using synthetic inputs. It does not measure human-verified one-way accuracy.

Optional separate runs from the project directory use Train-Converter.bat --mode books or Train-Converter.bat --mode smoke. Resume with the same arguments. The smoke run is a short GPU diagnostic only.

## Calibrated INT8 export

Use the isolated environment from the project root after a full training run. Run calibrate.py once per new model. If the calibration already exists, skip that line to preserve its validation thresholds.

    $python = '.\.models\script-trainer\venv\Scripts\python.exe'
    & $python -B -X utf8 training\calibrate.py
    & $python -B -X utf8 training\test_quantize.py
    & $python -B -X utf8 -u training\quantize.py

The export writes model-int8.npz and comparison.json under .models\script-trainer\full\calibration\int8. It verifies the calibrated FP32 counts on both splits, reloads the exported file, then measures both signed INT8 changes and final character decisions against the same reconstruction targets. The per-character thresholds are frozen. The counts under delta compare INT8 against FP32. The counts under int8 compare the combined converter against OpenCC.

The NPZ contains named NumPy arrays without pickle. Decode the metadata byte array as UTF-8 JSON. Config carries the vocabulary, direction-specific candidate strings in class order, default threshold and per-source-character thresholds. Each weight matrix holds signed INT8 rows with a separate FP32 vector named by appending .scale. Biases remain FP32. Each input vector uses its own symmetric scale. Matrix products accumulate in INT32, followed by multiplication by the input and weight scales and addition of the bias. GRU gates and hidden states use FP32. The reference implementation uses PyTorch 2.14.1's private torch._int_mm operator. A runtime port should check output parity before use.

Wikipedia source: [Chinese Wikipedia contributors, December 2026](https://dumps.wikimedia.org/other/mediawiki_content_current/zhwiki/2026-12-01/xml/bzip2/), [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Article markup is stripped and paragraphs are filtered by script. OpenCC 1.4.2 provides candidate tables and synthetic inputs.

## V2 book experiment

Assumes the prepared V1 corpus, calibrated FP32 and INT8 V1 files, and the same CUDA environment. All results stay under .models\script-trainer. The new evaluation books are in %USERPROFILE%\Downloads\Backups\Hanstat-Eval and the second batch is in .models\script-trainer\supplement. Each uses Traditional and Simplified subfolders. Sources are [Haodoo](https://www.haodoo.net/?M=hd&P=100) and [Wenshuoge](https://github.com/zhpelo/wenshuoge/tree/8aaeb70b1acf42a6df0543512bc0c419f0d8072c). Keep EPUBs, cached text and private checkpoints local.

The prepared manifest records the file hashes, metadata, exclusions and split. Only run supplement.py for initial preparation. Preserve the manifest after training. The original 12 accepted downloads plus 10 later titles are held out. The remaining 45 supply 12 of 64 windows per batch for the extra run. Both runs use the same starting weights, 7,200 steps, seed, hard examples and generated contexts. The 25,680 generated labels reuse 107 patterns. The model learns character choices and separately estimates whether OpenCC's proposal is wrong. The evaluation code can pool votes for detected names within a book.

    $python = '.\.models\script-trainer\venv\Scripts\python.exe'
    & $python -B -X utf8 training\supplement.py
    .\Train-Converter-V2.bat
    .\Train-Converter-V2.bat --extra
    & $python -B -X utf8 -u training\evaluate_v2.py
    & $python -B -X utf8 -u training\compare_books.py
    & $python -B -X utf8 training\review_v2.py
    & $python -B -X utf8 -m unittest discover -s training -p 'test_*.py'

Use Pause-Converter.bat during training and wait for the safe shutdown message. Resume with the same V2 arguments. Completed training is skipped. Evaluation can be rerun from the start. The model directories are v2 and v2-extra. Neither replaces V1.

evaluate_v2.py sets confidence and gate thresholds on validation books by maximizing fixes minus three times newly introduced mismatches. It writes FP32 test.json and FP32 plus INT8 fresh.json under v2-extra. The all_mismatches field includes untouched positions beyond the candidate tables. Both reports use reconstruction from synthetic inputs. Different spellings, especially 裏 and 裡, can inflate counts. compare_books.py applies both validation policies to both sets of FP32 weights in fixed-policies.json. Negative net_change means the extra books reduced mismatches. The test sets have now been inspected. Keep a new blind set for future experiments.

review_v2.py writes challenge-predictions.tsv with 32 single-character proposals. Copy the file before entering independent labels in the reviewer column. Rerunning the script replaces its output. This diagnostic shares linguistic patterns with training and is unsuitable for estimating general accuracy.

## Web fiction

The local webnovel folder contains 20 byte ranges from [wdndev/webnovel-chinese](https://huggingface.co/datasets/wdndev/webnovel-chinese/tree/2bc802c06f5884f74cda1fe39be5d415feb48565), the revision pinned in NovelFreq. Its prepared/manifest.json records the shard numbers, byte offsets, lengths and SHA-256 digests. The files are named SHARD-OFFSET.jsonl. Preparation discards boundary records, parses title-author labels, filters paragraphs, samples up to about 110,000 Han characters per title and retains one title per normalized author name. Metadata is inferred and pen-name aliases can evade this check. Keep these text samples local.

The web run replaces 12 ordinary windows per Traditional-to-Simplified batch with web fiction. It reserves 25 titles for testing. The original V2 remains separate. Reports in v2-web include fixed_policy results at V2's original thresholds.

Traditional source credit goes to 睡半夜怎麼三更（2026）for [《睡半夜怎麼三更小說全集（繁體中文）》](https://huggingface.co/datasets/asd567557275/Traditional_Chinese_noval_authors_upload/tree/cd752186d57951bee10a879e5c2b5f4085c44b4f), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The original train.jsonl and dataset card are in tw-originals. Processing removes duplicate paragraphs, strips whitespace, skips damaged or short text and generates synthetic inputs with OpenCC. All 24 titles stay together as a single-author evaluation set. Preserve attribution and the description of changes.

With the downloads and V1/V2 artifacts already present, the commands from the project root are

    $python = '.\.models\script-trainer\venv\Scripts\python.exe'
    & $python -B -X utf8 training\webnovel.py
    .\Train-Converter-V2.bat --web
    & $python -B -X utf8 -u training\evaluate_webnovel.py
    & $python -B -X utf8 training\tw_originals.py
    & $python -B -X utf8 -u training\evaluate_webnovel.py --native

The blind.json file compares the two FP32 and INT8 versions on the 25 Simplified originals. The native.json file compares FP32 models on Traditional originals. Both sets have been evaluated and should be treated as known benchmarks going forward.
