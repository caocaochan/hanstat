"""Local Windows preparation. Only Wikimedia downloads use the network."""
import bz2
from collections import defaultdict
from functools import lru_cache
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

from lxml import etree, html
import mwparserfromhell
import numpy as np
import opencc

ROOT = Path(__file__).resolve().parents[1] / ".models/script-trainer"
BACKUPS = Path.home() / "Downloads/Backups"
DIRECTIONS = ("tw2s", "s2tw")
LENGTH = 128
WIKI = "https://dumps.wikimedia.org/other/mediawiki_content_current/zhwiki/2026-12-01/xml/bzip2/"
FILES = {
    "zhwiki-2026-12-01-p9525544p9674233.xml.bz2":
        (124947917, "243b7045014054141e425549055cc1d5ee79881b6a5ec5d6322fc8cb6c084d0b"),
    "zhwiki-2026-12-01-p1p4962209.xml.bz2":
        (2312811353, "6e459d93adc8b7452fcaa37a65d6a7349ffb29b20e0092cb119aaa6898bac0dd"),
    "zhwiki-2026-12-01-p4962210p9525543.xml.bz2":
        (2420872813, "88c3c8bb42fa75806713a69e9823f5544121584de4afd170584b51a780cb4f15"),
}
HAN = re.compile(r"[\u3400-\u4dbf\u4e00-\u9fff]")
BROKEN = re.compile(r"[□�\ue000-\uf8ff]")
S_ONLY = re.compile("[这们说个为时对还过发会没头么经让边样开给从见实话间问听吗爱学书风声门长无现动国东马业产车万与历来两点区学数]")
T_ONLY = re.compile("[這們說個為時對還過發會沒頭麼經讓邊樣開給從見實話間問聽嗎愛學書風聲門長無現動國東馬業產車萬與歷來兩點區學數]")
CONVERT = {d: opencc.OpenCC(d).convert for d in DIRECTIONS}


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def write_atomic(path, writer):
    tmp = path.with_suffix(path.suffix + ".tmp")
    with tmp.open("wb") as f:
        writer(f)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def write_json(path, obj):
    data = json.dumps(obj, ensure_ascii=False, sort_keys=True, indent=2).encode()
    write_atomic(path, lambda f: f.write(data))


def download(name, check):
    size, expected = FILES[name]
    path = ROOT / "wiki" / name
    path.parent.mkdir(parents=True, exist_ok=True)
    part = path.with_suffix(".bz2.part")
    if not path.exists():
        if not part.exists() or part.stat().st_size != size:
            print("Downloading", name, "(resumable)")
            cmd = ["curl.exe", "--fail", "--location", "--proto", "=https", "--retry", "4",
                   "--connect-timeout", "30", "--speed-limit", "1024", "--speed-time", "600",
                   "-A", "HanstatTraining/0.1 (https://github.com/caocaochan/hanstat)",
                   "-C", "-", "-o", str(part), WIKI + name]
            proc = subprocess.Popen(cmd)
            try:
                while proc.poll() is None:
                    check()
                    try:
                        proc.wait(1)
                    except subprocess.TimeoutExpired:
                        pass
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait()
            if proc.returncode:
                raise RuntimeError(f"Download failed ({proc.returncode}). Relaunch to retry {part}")
        if digest(part) != expected:
            os.replace(part, part.with_suffix(".bad"))
            raise ValueError(f"Invalid checksum for {name}. Quarantined. Relaunch to retry.")
        os.replace(part, path)
    elif digest(path) != expected:
        raise ValueError(f"Checksum mismatch: move {path} aside before trying again.")
    print("Verified", name)
    return path


@lru_cache
def candidates():
    """Build variant sets from the dictionaries in the pinned OpenCC wheel."""
    base = Path(opencc.__file__).parent / "clib"
    with tempfile.TemporaryDirectory(dir=ROOT) as folder:
        def read(name):
            out = Path(folder) / (name + ".txt")
            subprocess.run([base / "bin/opencc_dict.exe", "-i", base / f"share/opencc/{name}.ocd2",
                            "-o", out, "-f", "ocd2", "-t", "text"], check=True)
            data = {}
            for line in out.read_text("utf8").splitlines():
                key, vals = line.split("\t")
                data[key] = [v for v in vals.split() if HAN.fullmatch(v)]
            return data
        st, ts, tw, rev = map(read, ["STCharacters", "TSCharacters", "TWVariants", "TWVariantsRev"])
    sets = {d: defaultdict(set) for d in DIRECTIONS}
    for key, vals in st.items():
        for v in vals:
            sets["s2tw"][key].update(tw.get(v, [v]))
    for key in ts.keys() | rev.keys():
        for v in rev.get(key, [key]):
            sets["tw2s"][key].update(ts.get(v, [v]))
    # Regional orthography merges some words with otherwise unchanged characters.
    sets["tw2s"]["著"].update("着著")
    sets["tw2s"]["乾"].update("干乾")
    sets["tw2s"]["覆"].update("覆复")
    sets["s2tw"]["面"].update("面麵")
    return {d: {k: "".join(sorted(v)) for k, v in table.items()
                if len(v) > 1 and HAN.fullmatch(k)} for d, table in sets.items()}


def split_books():
    """Assign whole authors to splits before any training or sampling."""
    items = []
    for rel, direction in [("JJWXC/Broken", "tw2s"), ("Readmoo", "s2tw"), ("Readmoo/Finished", "s2tw")]:
        directory = BACKUPS / rel
        files = sorted(directory.glob("*.epub"))  # deliberately non-recursive
        if not files and rel != "Readmoo/Finished":
            raise FileNotFoundError(f"No EPUB files in {directory}")
        for path in files:
            with zipfile.ZipFile(path) as book:
                opf = next(n for n in book.namelist() if n.lower().endswith(".opf"))
                doc = etree.fromstring(book.read(opf), etree.XMLParser(resolve_entities=False, no_network=True))
                author = doc.xpath('string((//*[local-name()="creator"])[1])').strip()
            if not author and " - " in path.stem:
                author = path.stem.rsplit(" - ", 1)[1].strip()
            if not author:
                raise ValueError(f"Missing author: {path.name}")
            author = CONVERT["tw2s"](re.sub(r"\s+", "", author.casefold()))
            items.append({"file": str(path.relative_to(BACKUPS)), "author": author,
                          "direction": direction, "sha256": digest(path)})
    authors = sorted({i["author"] for i in items}, key=lambda a: hashlib.sha256(a.encode()).digest())
    n = max(1, round(len(authors) / 10))
    for item in items:
        ix = authors.index(item["author"])
        item["split"] = "test" if ix < n else "valid" if ix < 2*n else "train"
    return items


def chapters(item):
    with zipfile.ZipFile(BACKUPS / item["file"]) as book:
        seen = set()
        for name in book.namelist():
            if not re.search(r"\.x?html?$", name, re.I) or "moo_extra/" in name:
                continue
            if re.search(r"(^|/)(cover|nav|toc|index|copyright|contents?|titlepage|colophon)\.", name, re.I):
                continue
            if item["direction"] == "tw2s" and "chapter" not in name.lower():
                continue
            doc = html.fromstring(book.read(name), parser=html.HTMLParser(encoding="utf-8", no_network=True))
            for node in doc.xpath("//script|//style|//rt|//rp|//nav|//h1|//h2|//h3|//h4|//h5|//h6"):
                node.drop_tree()
            text = "".join(doc.xpath("//body//text()"))
            text = re.sub(r"\s+", "", text)
            key = hashlib.sha256(text.encode()).digest()
            if key not in seen and len(HAN.findall(text)) >= 100:
                seen.add(key)
                yield text


def wiki_pages(path):
    with bz2.open(path) as src:
        for _, page in etree.iterparse(src, events=("end",), tag="{*}page",
                                       resolve_entities=False, no_network=True):
            if page.findtext("{*}ns") == "0" and page.find("{*}redirect") is None:
                yield page.findtext("{*}revision/{*}text") or ""
            page.clear()
            while page.getprevious() is not None:
                del page.getparent()[0]


def wiki_paragraphs(raw):
    for line in raw.splitlines():
        line = line.strip()
        if len(line) < 40 or line.startswith(("{", "|", "}", "!", "=", "#", "<", "*", ":", ";", "[[File:")):
            continue
        if "-{" in line or "}-" in line or BROKEN.search(line):
            continue
        line = re.sub(r"(?is)<ref\b[^>]*(?:/>|>.*?</ref\s*>)", "", line)
        try:
            text = mwparserfromhell.parse(line).strip_code().strip()
        except (ValueError, RecursionError, mwparserfromhell.parser.ParserError):
            continue
        if any(c in text for c in "{}<>|[]") or len(HAN.findall(text)) < max(24, len(text)*.55):
            continue
        s, t = len(S_ONLY.findall(text)), len(T_ONLY.findall(text))
        if min(s, t) == 0 and max(s, t) >= 4:
            yield ("tw2s" if s else "s2tw"), text


def rows(texts, direction):
    """Fixed windows of synthetic source, authentic target and round-trip baseline."""
    if not texts:
        return np.empty((0, 3, LENGTH), dtype=np.uint16)
    target = "\n".join(texts)
    source = CONVERT["s2tw" if direction == "tw2s" else "tw2s"](target)
    baseline = CONVERT[direction](source)
    chunks = []
    for src, gold, base in zip(source.split("\n"), texts, baseline.split("\n"), strict=True):
        if len(src) != len(gold) or len(base) != len(gold):
            continue
        for start in range(0, len(src), LENGTH):
            part = slice(start, start + LENGTH)
            if len(gold[part]) < 8 or BROKEN.search(gold[part]):
                continue
            chunks.append("".join(s[part].ljust(LENGTH, "\0") for s in (src, gold, base)))
    codes = np.frombuffer("".join(chunks).encode("utf-32le"), dtype="<u4").reshape(-1, 3, LENGTH)
    return np.where(codes > 65535, 1, codes).astype(np.uint16)


def cache_shard(path, arrays):
    write_atomic(path, lambda f: np.savez(f, **arrays))


def prepare_books(cache, items, check):
    for i, item in enumerate(items):
        check()
        path = cache / f"book-{i:04d}.npz"
        if path.exists():
            continue
        if i % 10 == 0:
            print(f"Preparing book {i+1}/{len(items)}")
        cache_shard(path, {item["direction"]: rows(list(chapters(item)), item["direction"])})


def prepare_wiki(cache, path, check, limit=None):
    """On restart, replay XML to the committed page boundary without tokenizing again."""
    prefix = path.stem
    done = cache / (prefix + ".done")
    if done.exists():
        return
    batch = 5000
    data = {d: {} for d in DIRECTIONS}
    def commit(file):
        cache_shard(file, {d: rows(list(v), d) for d, v in data.items()})
        for v in data.values():
            v.clear()
    count = 0
    for i, raw in enumerate(wiki_pages(path)):
        if limit and i >= limit:
            break
        if i % 100 == 0:
            check()
        if i % batch == 0:
            file = cache / f"{prefix}-{i//batch:05d}.npz"
            skip = file.exists()
            if i % 25000 == 0:
                print(f"{prefix}: {i:,} articles" + (" (replaying)" if skip else ""))
        if not skip:
            for d, text in wiki_paragraphs(raw):
                data[d][text] = None
            if i % batch == batch - 1:
                commit(file)
        count = i+1
    if not count:
        raise ValueError(f"No article text in {path}")
    if count % batch and not skip:
        commit(file)
    write_json(done, {"articles": count})
    print(f"{prefix}: finished {count:,} articles")
