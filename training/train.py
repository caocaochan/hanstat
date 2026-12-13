"""Train an offline Taiwan Traditional / Simplified character disambiguator."""
import argparse
import contextlib
import hashlib
import json
import math
import msvcrt
import os
from pathlib import Path
import signal
import time

os.environ.setdefault("CUBLAS_WORKSPACE_CONFIG", ":4096:8")

from corpus import (DIRECTIONS, FILES, LENGTH, ROOT, candidates, digest, download,
                    prepare_books, prepare_wiki, split_books, write_atomic, write_json)

PAUSE = ROOT / "pause.request"
SEED = 1731
SAVE_SECONDS = 60
STOP = False


class Paused(Exception):
    pass


def request_stop(*_):
    global STOP
    STOP = True


def stopping():
    return STOP or PAUSE.exists()


def check():
    if stopping():
        raise Paused()


@contextlib.contextmanager
def exclusive():
    ROOT.mkdir(parents=True, exist_ok=True)
    with (ROOT / "running.lock").open("a+b") as lock:
        lock.seek(0)
        try:
            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError as exc:
            raise RuntimeError("The training launcher is already running.") from exc
        try:
            PAUSE.unlink(missing_ok=True)
            signal.signal(signal.SIGINT, request_stop)
            signal.signal(signal.SIGBREAK, request_stop)
            yield
        finally:
            lock.seek(0)
            msvcrt.locking(lock.fileno(), msvcrt.LK_UNLCK, 1)


def prepare(mode):
    cache = ROOT / "prepared-v1"
    cache.mkdir(exist_ok=True)
    inventory = cache / "inventory.json"
    if inventory.exists():
        items = json.loads(inventory.read_text("utf8"))
        # Freeze the author split. Never mix changed data into a resumed run.
        from corpus import BACKUPS
        for i, item in enumerate(items):
            if not (cache / f"book-{i:04d}.npz").exists():
                if digest(BACKUPS / item["file"]) != item["sha256"]:
                    raise ValueError(f"Original book changed: {item['file']}")
    else:
        items = split_books()
        write_json(inventory, items)
    prepare_books(cache, items, check)
    if mode != "books":
        for name in FILES:
            check()
            if not (cache / (Path(name).stem + ".done")).exists():
                prepare_wiki(cache, download(name, check), check)
            if mode == "smoke":
                break
    return cache, items


def restore(run, signature):
    import torch
    files = sorted(run.glob("checkpoint-*.pt"), reverse=True)
    for path in files:
        try:
            state = torch.load(path, map_location="cpu", weights_only=True)
        except Exception as e:
            print(f"Unreadable {path.name}: {e}. Trying previous checkpoint.")
            continue
        if state["signature"] != signature:
            raise RuntimeError("Training settings or data changed. Existing run left untouched.")
        print(f"Resuming {path.name} at completed step {state['step']:,}")
        return state
    if files:
        raise RuntimeError("No readable checkpoint. Refusing to overwrite this run.")
    return None


def train(cache, items, mode, stop_after):
    import numpy as np
    import torch
    from classifier import BATCH, THRESHOLD, WIDTH, Classifier, Examples, evaluate, load_data

    if not torch.cuda.is_available():
        raise RuntimeError("CUDA unavailable. Check your NVIDIA driver and CUDA PyTorch installation.")
    print("Device:", torch.cuda.get_device_name(), "| PyTorch", torch.__version__)
    torch.use_deterministic_algorithms(True)
    torch.manual_seed(SEED)
    rng = np.random.default_rng(SEED)
    run = ROOT / ("smoke-v2" if mode == "smoke" else mode)
    run.mkdir(exist_ok=True)
    smoke = mode == "smoke"
    data, vocab, data_hash = load_data(cache, items, mode != "books", check, smoke)
    examples = Examples(vocab, "cuda", data)
    model = Classifier(examples.k).cuda()
    optimizer = torch.optim.AdamW(model.parameters(), lr=.002)
    pretrain = 0 if mode == "books" else math.ceil(sum(len(data["wiki", d]) for d in DIRECTIONS)*2/BATCH)
    book_fraction = 1 if mode == "books" else .8
    specialize = math.ceil(sum(len(data["train", d]) for d in DIRECTIONS)*6/(BATCH*book_fraction))
    if smoke:
        pretrain, specialize = 6, 14
    total = pretrain + specialize
    config = dict(mode=mode, seed=SEED, length=LENGTH, width=WIDTH, batch=BATCH, choices=examples.k,
                  steps=[pretrain, specialize], data=data_hash, vocab=vocab.tolist(),
                  candidates=candidates(), threshold=THRESHOLD, version=1, torch=str(torch.__version__))
    signature = hashlib.sha256(json.dumps(config, sort_keys=True).encode()).hexdigest()
    state = restore(run, signature)
    step, best_loss, best, last_eval = 0, float("inf"), None, -1
    if state:
        model.load_state_dict(state["model"])
        optimizer.load_state_dict(state["optimizer"])
        step, best_loss, best = state["step"], state["best_loss"], state["best"]
        last_eval = state["last_eval"]
        rng.bit_generator.state = state["sampler"]
        torch.set_rng_state(state["cpu_rng"])
        torch.cuda.set_rng_state(state["cuda_rng"])
        del state
    else:
        write_json(run / "config.json", config)
    print(f"{sum(p.numel() for p in model.parameters()):,} parameters | "
          f"Wikipedia {pretrain:,} steps + fiction {specialize:,} steps")
    last_save = time.monotonic()
    def save():
        nonlocal last_save
        snapshot = dict(signature=signature, step=step, model=model.state_dict(),
                        optimizer=optimizer.state_dict(), best=best, best_loss=best_loss,
                        last_eval=last_eval, sampler=rng.bit_generator.state,
                        cpu_rng=torch.get_rng_state(), cuda_rng=torch.cuda.get_rng_state())
        path = run / f"checkpoint-{step:09d}.pt"
        write_atomic(path, lambda f: torch.save(snapshot, f))
        for old in sorted(run.glob("checkpoint-*.pt"), reverse=True)[3:]:
            old.unlink()
        print(f"Saved {path.name} ({step:,}/{total:,})")
        last_save = time.monotonic()

    if not step:
        save()
    started = time.monotonic()
    initial = step
    period = max(1, specialize//6)
    try:
        while True:
            check()
            if step >= pretrain and step != last_eval and (step == total or (step-pretrain) % period == 0):
                metrics = evaluate(model, examples, data, "valid", check)
                loss = sum(m["cross_entropy"] for m in metrics.values())
                if loss < best_loss:
                    best_loss = loss
                    best = {k: v.detach().cpu().clone() for k, v in model.state_dict().items()}
                last_eval = step
                write_json(run / f"validation-{step:09d}.json", metrics)
                save()
            if step >= total:
                break
            if stop_after and step-initial >= stop_after:
                raise Paused()
            # Alternate directions; one in five batches per direction remains Wikipedia.
            d = DIRECTIONS[step % 2]
            wiki = step < pretrain or (mode != "books" and (step-pretrain) % 10 < 2)
            pool = data["wiki" if wiki else "train", d]
            raw = pool[rng.integers(len(pool), size=BATCH)]
            offset, length = (step, pretrain) if step < pretrain else (step-pretrain, specialize)
            peak = .002 if step < pretrain or not pretrain else .0008
            lr = peak*(.1+.9*(1+math.cos(math.pi*offset/length))/2)
            optimizer.param_groups[0]["lr"] = lr
            optimizer.zero_grad(set_to_none=True)
            loss = examples.objective(model, raw, d)
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1., error_if_nonfinite=True)
            optimizer.step()
            step += 1
            if step % 100 == 0 or step == initial+1:
                speed = (step-initial)/max(.001, time.monotonic()-started)
                print(f"{step:,}/{total:,} | {d} loss {loss.item():.4f} | {speed:.1f} steps/s"
                      f" | estimated {(total-step)/speed/60:.1f} min left")
            if time.monotonic()-last_save >= SAVE_SECONDS or step == pretrain:
                save()
        model.load_state_dict(best)
        report = evaluate(model, examples, data, "test", check)
        write_atomic(run / "model.pt", lambda f: torch.save({"config": config, "model": best}, f))
        write_json(run / "test.json", report)
        print("Finished. Best validation model and reconstruction scores:", run)
    except Paused:
        # Testing temporarily swaps in the best weights. Never save them as the final optimizer state.
        if step < total or last_eval != total:
            save()
        raise


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", choices=["full", "books", "smoke"], default="full")
    parser.add_argument("--prepare-only", action="store_true")
    parser.add_argument("--stop-after", type=int, help="pause after N more updates (for testing)")
    args = parser.parse_args()
    with exclusive():
        print(f"Mode: {args.mode} | Working directory: {ROOT}")
        print("Use Pause-Converter.bat or Ctrl+C once, then wait for the safe shutdown message.")
        try:
            cache, items = prepare(args.mode)
            check()
            if not args.prepare_only:
                train(cache, items, args.mode, args.stop_after)
        except Paused:
            print("Paused. Safe to shut down. Run the same launcher to continue.")
        else:
            print("Safe to shut down.")


if __name__ == "__main__":
    main()
