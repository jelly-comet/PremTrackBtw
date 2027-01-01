"""Plans the films of every player in a folder of demos and runs all the checkers over them.

    python -I all.py FILM DEMOS OUT --data ~/film [--players N] [-j3]

FILM is the built example: `cargo build --release -p cs2-film --example film`, then target/release/examples/film.
OUT gets a plan and a check result for each film, named by the demo and the player's number, never by who it is.
Every line printed at the end is something to look at. Needs what check.py needs.
"""
import argparse
import collections
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from demo_facts import Facts  # noqa: E402


def python(script, *args):
    done = subprocess.run([sys.executable, "-I", HERE / script, *args], capture_output=True, text=True)
    return done.stdout + (done.stderr if done.returncode else "")


def hidden(text):
    return re.sub(r"7656\d{13}", "<id>", text)


def main():
    args = argparse.ArgumentParser()
    args.add_argument("film", type=Path)
    args.add_argument("demos", type=Path)
    args.add_argument("out", type=Path)
    args.add_argument("--data", type=Path, default=Path.home() / "film")
    args.add_argument("--players", type=int, default=10)
    args.add_argument("-j", type=int, default=3)
    a = args.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    cache, maps = a.data / "check", a.data / "maps"
    cache.mkdir(parents=True, exist_ok=True)

    def plan(job):
        demo, number, who = job
        to = a.out / f"{demo.stem}-{number}.webm"
        done = subprocess.run([a.film, demo, str(who), "--plan", "--out", to, "--data", a.data], capture_output=True, text=True)
        if done.returncode:
            return None, f"NO FILM {to.stem}: {hidden(done.stderr.strip().splitlines()[-1])}"
        plan = to.with_suffix(".json")
        said = python("check.py", demo, plan, "--maps", maps)
        to.with_suffix(".txt").write_text(said, encoding="utf-8")
        return plan, said

    for demo in sorted(a.demos.glob("*.dem")):
        # Bots have no account.
        players = [i for i in sorted(Facts(demo, cache).ids) if i > 10**16][:a.players]
        with ThreadPoolExecutor(a.j) as pool:
            films = list(pool.map(plan, [(demo, n, who) for n, who in enumerate(players)]))
        plans = [p for p, _ in films if p]
        print(f"== {demo.stem}: {len(plans)} of {len(players)} films", flush=True)
        for plan_file, said in films:
            lines = [l for l in said.splitlines() if re.search(r"\[(?!.*cannot)|NO FILM|Error", l)]
            print(*(f"  {hidden(l)[:240]}" for l in lines), sep="\n", end="\n" if lines else "")
        if plans:
            written = python("check_written.py", demo, *plans, "--cache", cache)
            print(*(f"  {hidden(l)[:240]}" for l in written.splitlines() if l.startswith("  ")), sep="\n")
            seen = python("check_camera.py", demo, *plans, "--maps", maps, "--cache", cache)
            (a.out / f"{demo.stem}.camera.jsonl").write_text(seen, encoding="utf-8")
            sums = collections.Counter()
            for name, n in re.findall(r'"(pictures|wall|hidden|kills|kills_missed|deaths|deaths_missed)": (\d+)', seen):
                sums[name] += int(n)
            print("  camera", dict(sums), flush=True)


if __name__ == "__main__":
    main()
