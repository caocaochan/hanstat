"""A direction-specific candidate classifier on a shared character encoder."""
from collections import defaultdict
import hashlib

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from corpus import DIRECTIONS, FILES, candidates, digest

VOCAB = 16384
WIDTH = 128
BATCH = 64
THRESHOLD = .99


class Classifier(nn.Module):
    def __init__(self, num_choices):
        super().__init__()
        self.embedding = nn.Embedding(VOCAB, WIDTH, padding_idx=0)
        self.encoder = nn.GRU(WIDTH, WIDTH, num_layers=2, bidirectional=True, batch_first=True)
        self.heads = nn.ModuleDict({d: nn.Linear(2*WIDTH, num_choices) for d in DIRECTIONS})

    def forward(self, x, direction):
        states, _ = self.encoder(F.dropout(self.embedding(x), .15, self.training))
        return self.heads[direction](states)


def load_data(cache, items, wiki, check, smoke=False):
    """Load raw uint16 character triples. Exclude evaluation books from vocabulary counts."""
    chunks = defaultdict(list)
    freq = np.zeros(65536, dtype=np.int64)
    fingerprint = hashlib.sha256()
    tables = candidates()
    allowed = {}
    for d, groups in tables.items():
        valid = np.zeros(65536, dtype=bool)
        valid[list(map(ord, groups))] = True
        allowed[d] = valid

    def add(path, split):
        check()
        fingerprint.update(path.name.encode())
        fingerprint.update(digest(path).encode())
        with np.load(path) as arrays:
            for d in arrays.files:
                rows = arrays[d]
                rows = rows[allowed[d][rows[:, 0]].any(axis=1)]
                if smoke:
                    rows = rows[:128]
                if not len(rows):
                    continue
                chunks[split, d].append(rows)
                if split in ("train", "wiki"):
                    freq[:] += np.bincount(rows[:, 0].ravel(), minlength=65536)

    for i, item in enumerate(items):
        add(cache / f"book-{i:04d}.npz", item["split"])
    if wiki:
        for path in sorted(cache.glob("zhwiki-*.npz")):
            if smoke and not path.name.startswith(next(iter(FILES)).removesuffix(".bz2")):
                continue
            add(path, "wiki")
    splits = ["train", "valid", "test"] + (["wiki"] if wiki else [])
    data = {}
    for split in splits:
        for d in DIRECTIONS:
            key = split, d
            if not chunks[key]:
                raise ValueError(f"No data for {key}")
            data[key] = np.concatenate(chunks.pop(key))
            print(f"{split:5s} {d}: {len(data[key]):,} windows")
    # Keep every ambiguous source in the vocabulary. 0 is padding, 1 unknown.
    for d in DIRECTIONS:
        freq[list(map(ord, tables[d]))] += 10**10
    freq[:2] = -1
    vocab = np.r_[0, 1, np.argsort(-freq, kind="stable")[:VOCAB-2]]
    return data, vocab, fingerprint.hexdigest()


class Examples:
    def __init__(self, vocab, device, train):
        self.device = device
        self.groups = candidates()
        self.k = max(len(opts) for groups in self.groups.values() for opts in groups.values())
        self.token = np.ones(65536, dtype=np.int64)
        self.token[vocab] = np.arange(len(vocab))
        self.choices, self.weights = {}, {}
        for d, groups in self.groups.items():
            table = np.zeros((VOCAB, self.k), dtype=np.int64)
            for src, opts in groups.items():
                table[self.token[ord(src)], :len(opts)] = list(map(ord, opts))
            # Temper the class imbalance using only the training books.
            counts = np.zeros_like(table)
            raw = train["train", d]
            for i in range(0, len(raw), 4096):
                src, gold = raw[i:i+4096, :2].transpose(1, 0, 2)
                ids = self.token[src]
                matches = (table[ids] == gold[..., None]) & (gold[..., None] != 0)
                row, col, label = np.nonzero(matches)
                np.add.at(counts, (ids[row, col], label), 1)
            weight = np.sqrt((counts.max(1, keepdims=True)+1) / (counts+1)).clip(1, 8)
            self.weights[d] = torch.as_tensor(weight, device=device, dtype=torch.float32)
            self.choices[d] = torch.as_tensor(table, device=device)

    def batch(self, model, raw, d):
        x = torch.as_tensor(self.token[raw[:, 0]], device=self.device)
        gold = torch.as_tensor(raw[:, 1].astype(np.int64), device=self.device)
        options = self.choices[d][x]
        matches = (options == gold.unsqueeze(-1)) & (options != 0)
        valid = matches.any(-1)
        labels = matches.long().argmax(-1)
        scores = model(x, d).masked_fill(options == 0, -1e4)
        loss = F.cross_entropy(scores.transpose(1, 2), labels, reduction="none")
        return loss, valid, labels, x, scores, options, gold

    def objective(self, model, raw, d):
        loss, valid, labels, x, *_ = self.batch(model, raw, d)
        w = self.weights[d][x, labels] * valid
        return (w * loss).sum() / w.sum().clamp_min(1)


@torch.no_grad()
def evaluate(model, examples, data, split, check):
    model.eval()
    report = {}
    for d in DIRECTIONS:
        rows = data[split, d]
        totals = np.zeros(9, dtype=np.float64)
        for i in range(0, len(rows), BATCH):
            check()
            raw = rows[i:i+BATCH]
            loss, valid, _, x, scores, opts, gold = examples.batch(model, raw, d)
            prob, label = scores.softmax(-1).max(-1)
            pred = opts.gather(-1, label.unsqueeze(-1)).squeeze(-1)
            base = torch.as_tensor(raw[:, 2].astype(np.int64), device=examples.device)
            use = (prob >= THRESHOLD) & (opts[..., 0] != 0)
            output = torch.where(use, pred, base)
            considered = opts[..., 0] != 0
            before, after = base != gold, output != gold
            totals += torch.stack([
                valid.sum(), (loss * valid).sum(), considered.sum(),
                (before & considered).sum(), (after & considered).sum(),
                (before & ~after).sum(), (~before & after).sum(),
                (pred.ne(gold) & considered).sum(), (output != base).sum(),
            ]).cpu().numpy()
        n, ce, total, before, after, fixes, harms, raw_errors, edits = totals
        if n == 0:
            raise ValueError(f"No scorable positions for {split} {d}")
        report[d] = dict(positions=int(total), unsupported=int(total-n), cross_entropy=float(ce/n),
                         opencc_errors=int(before), model_errors=int(raw_errors),
                         combined_errors=int(after), fixed=int(fixes), introduced=int(harms),
                         overrides=int(edits))
        print(f"{split} {d} | {total:,.0f} ambiguous | OpenCC {before:,.0f} mismatches"
              f" | combined {after:,.0f} | fixed {fixes:,.0f} | introduced {harms:,.0f}")
    model.train()
    return report
