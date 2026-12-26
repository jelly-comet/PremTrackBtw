"""Writes sealed.json: the matches nobody may open, chosen from names only.

    python seal.py LISTS_DIR ESTA_INDEX.tsv

LISTS_DIR holds the Hugging Face file listings, one [[path, size], ...] JSON
per repository, named owner__repo.json. ESTA_INDEX.tsv has one line per match:
file, map, and the text after "matchId" that ends the file. No position, kill
or result is read. The choice is fixed here, so running it again on the same
lists gives the same file.
"""
import collections
import hashlib
import json
import re
import sys

PREMIER = 120  # of the 286 Valve demos, by hash of the match number
CSGO_EVENT = "PGL Major Stockholm 2021"
CS2_EVENT = "IEM Cologne Major 2026"
CS2_SLUG = re.compile(r"iem[-_]cologne[-_]major([-_]2026)?")
SHARE = "ABCDEFGHJKLMNOPQRSTUVWXYZabcdefhijkmnopqrstuvwxyz23456789"


def teams(path):
    """The two teams of a demo named a-vs-b-m1-map.dem, in a fixed order."""
    name = re.sub(r"\.dem$", "", path.split("/")[-1])
    name = re.sub(r"-m\d.*$", "", name)
    return tuple(sorted(name.split("-vs-")))


def valve_id(path):
    """The match number of a Valve demo, from its file name or share code."""
    name = path.split("/")[-1].split(".")[0]
    if not name.startswith("CSGO-"):
        return int(name.split("_")[0])
    n = 0
    for c in reversed(name[5:].replace("-", "")):
        n = n * 57 + SHARE.index(c)
    return int.from_bytes(n.to_bytes(18, "big")[8:16], "little")


def main(lists, esta_index):
    load = lambda repo: [p for p, _ in json.load(open(f"{lists}/{repo}.json"))]

    esta = {}
    for line in open(esta_index):
        file, _, tail = line.rstrip("\n").split("\t")
        event = re.search(r'"competitionName": "([^"]*)"', tail)
        if event is None:
            sys.exit(f"no event name for {file}")
        if event.group(1).startswith(CSGO_EVENT):
            kind = "lan" if "/lan/" in file else "online"
            esta[f"{kind}/{file.split('/')[-1].split('.')[0]}"] = event.group(1)

    archive = [p for p in load("cs2povarchive__cs2-demos") if CS2_SLUG.search(p)]
    hltv = sorted({p.split("/")[1].split("-")[0] for p in archive})
    pairs = {teams(p) for p in archive}
    # This collection does not name events. Off limits: the same HLTV match,
    # or no match number and the same two teams, which may be the same match.
    chimera = []
    for p in load("skkwowee__chimera-cs2"):
        if p.endswith(".dem"):
            number = re.search(r"/(\d{7})/", p)
            if number.group(1) in hltv if number else teams(p) in pairs:
                chimera.append(p)
    gated = [p for p in load("PriceWang__cs2dem") if CS2_SLUG.search(p)]

    valve = [p for p in load("dkmgaming__cs2-demos") if p.startswith("demos/")]
    order = sorted(valve, key=lambda p: hashlib.sha256(f"sealed{valve_id(p)}".encode()).hexdigest())
    premier = sorted(order[:PREMIER])

    out = {
        "csgo": {"event": CSGO_EVENT, "source": "github.com/pnxenopoulos/esta",
                 "stages": dict(sorted(collections.Counter(esta.values()).items())), "files": sorted(esta)},
        "cs2_pro": {"event": CS2_EVENT, "test_source": "huggingface.co/datasets/cs2povarchive/cs2-demos",
                    "hltv_matches": hltv,
                    "files": {"cs2povarchive/cs2-demos": sorted(archive),
                              "skkwowee/chimera-cs2": sorted(chimera),
                              "PriceWang/cs2dem": sorted(gated)}},
        "cs2_premier": {"event": f"{PREMIER} of {len(valve)} Valve matches, by hash of the match number",
                        "source": "huggingface.co/datasets/dkmgaming/cs2-demos",
                        "valve_matches": sorted(str(valve_id(p)) for p in premier),
                        "files": {"dkmgaming/cs2-demos": premier}},
    }
    json.dump(out, open("sealed.json", "w"), indent=1)
    print(len(esta), "CS:GO;", len(archive), "CS2 event demos from", len(hltv), "matches;",
          len(chimera), "copies or possible copies;", len(premier), "Valve")


if __name__ == "__main__":
    main(*sys.argv[1:])
