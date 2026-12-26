"""Turns one CS2CD match (ordinary players, already tables, CC BY 4.0) into the format in FORMAT.md.

    python cs2cd.py FOLDER/N OUT.npz [--sealed]            one match, such as no_cheater_present/7
    python cs2cd.py all OUT_DIR PROCS                      every match without a known cheater that is not sealed

https://huggingface.co/datasets/CS2CD/CS2CD.Counter-Strike_2_Cheat_Detection
"""
import json, os, subprocess, sys, tempfile
import polars as pl
from common import refuse_sealed
from cs2 import CT, NoRounds, T, build

REPO = "CS2CD/CS2CD.Counter-Strike_2_Cheat_Detection"
SIDE = {2: T, 3: CT}
GUN = {"AK-47": "ak47", "M4A4": "m4a1", "M4A1-S": "m4a1_silencer", "Galil AR": "galilar", "FAMAS": "famas", "AUG": "aug", "SG 553": "sg556", "SSG 08": "ssg08",
       "AWP": "awp", "G3SG1": "g3sg1", "SCAR-20": "scar20", "MAC-10": "mac10", "MP9": "mp9", "MP7": "mp7", "MP5-SD": "mp5sd", "UMP-45": "ump45", "P90": "p90",
       "PP-Bizon": "bizon", "Nova": "nova", "XM1014": "xm1014", "Sawed-Off": "sawedoff", "MAG-7": "mag7", "M249": "m249", "Negev": "negev"}
OTHER = {"Glock-18": "glock", "USP-S": "usp_silencer", "P2000": "hkp2000", "P250": "p250", "Tec-9": "tec9", "Five-SeveN": "fiveseven", "CZ75-Auto": "cz75a",
         "CZ75 Auto": "cz75a", "Dual Berettas": "elite", "Desert Eagle": "deagle", "R8 Revolver": "revolver", "Smoke Grenade": "smokegrenade", "Flashbang": "flashbang",
         "High Explosive Grenade": "hegrenade", "Molotov": "molotov", "Incendiary Grenade": "incendiary", "Decoy Grenade": "decoy"}
COLS = {"X": "x", "Y": "y", "Z": "z", "velocity_X": "velocity_x", "velocity_Y": "velocity_y", "pitch": "pitch", "yaw": "yaw", "health": "health", "armor_value": "armor",
        "has_helmet": "has_helmet", "has_defuser": "has_defuser", "current_equip_value": "equipment_value", "is_scoped": "is_scoped", "is_defusing": "is_defusing",
        "ducked": "is_crouched"}


def number(player):
    return int(player.split("_")[1]) if player and player.startswith("Player_") else 0


class Tables:
    """The tables cs2.build() reads from an awpy Demo."""

    def __init__(self, parquet, events):
        e = json.load(open(events))
        ev = lambda n: sorted((x for x in e.get(n) or []), key=lambda x: x["tick"])
        have = pl.scan_parquet(parquet).collect_schema().names()
        want = [*COLS, "tick", "steamid", "team_num", "inventory", "active_weapon_name", "approximate_spotted_by", "round_win_status", "round_win_reason",
                "is_warmup_period", "rank", "comp_rank_type", "last_place_name"]
        x = pl.read_parquet(parquet, columns=[c for c in want if c in have]).sort("tick")
        self.x = x = x.with_columns(sid=pl.col("steamid").map_elements(number, return_dtype=pl.Int64))
        self.header = {"map_name": e["CSstats_info"][0]["map"], "build_num": 0}
        self.at = lambda tick, who: next(iter(x.filter((pl.col("tick") == tick) & (pl.col("sid") == who)).to_dicts()), None)
        state = x.group_by("tick", maintain_order=True).agg(pl.col("round_win_status").first(), pl.col("round_win_reason").first(), pl.col("is_warmup_period").first())
        done = state.filter(pl.col("round_win_status").is_in([2, 3]))
        starts = [r["tick"] for r in ev("round_prestart")]
        warm = state.filter(pl.col("is_warmup_period"))["tick"].max() or 0
        rounds, lives = [], [r["tick"] for r in ev("round_freeze_end") if r["tick"] > warm]
        for n, live in enumerate(lives):
            limit = lives[n + 1] if n + 1 < len(lives) else 10 ** 9
            w = done.filter((pl.col("tick") > live) & (pl.col("tick") < limit)).head(1).to_dicts()
            if w:
                rounds.append(dict(round_num=len(rounds) + 1, start_tick=max([s for s in starts if s <= live], default=live), freeze_end_tick=live, end_tick=w[0]["tick"],
                                   winner=w[0]["round_win_status"], reason=w[0]["round_win_reason"], is_knife_round=False))
        self.rounds = pl.DataFrame(rounds)
        side = {r[0]: r[1] for r in x.group_by("sid").agg(pl.col("team_num").last()).iter_rows()}
        self.players = pl.DataFrame([dict(steamid=s, team_clan_name="") for s in side])
        bomb = [(b["tick"], n, number(b["user_steamid"])) for k, n in (("bomb_beginplant", "start_plant"), ("bomb_planted", "finish_plant"), ("bomb_dropped", "drop"),
                ("bomb_pickup", "pickup")) for b in ev(k)]
        B = []
        for tick, n, who in sorted(bomb):
            p = self.at(tick, who)
            if p:
                place = str(p.get("last_place_name"))
                B.append(dict(tick=tick, event=n, steamid=who, bombsite=place[-1] if place in ("BombsiteA", "BombsiteB") else None, x=p["X"], y=p["Y"], z=p["Z"]))
        self.bomb = pl.DataFrame(B)
        self.blinds = pl.DataFrame([dict(tick=b["tick"], victim_steamid=number(b["user_steamid"]), duration=b["blind_duration"]) for b in ev("player_blind")],
                                   schema=dict(tick=pl.Int64, victim_steamid=pl.Int64, duration=pl.Float64))
        self.smokes = self.clouds(ev("smokegrenade_detonate"), ev("smokegrenade_expired"), 1408)
        self.fires = self.clouds(ev("inferno_startburn"), ev("inferno_expire"), 448)
        K = []
        for k in ev("player_death"):
            a, v = number(k.get("attacker_steamid")), number(k["user_steamid"])
            pa, pv = self.at(k["tick"], a) or {}, self.at(k["tick"], v) or {}
            K.append(dict(tick=k["tick"], attacker_steamid=a, victim_steamid=v, headshot=k["headshot"], penetrated=k["penetrated"], thrusmoke=k["thrusmoke"],
                          **{f"{w}_{c}": p.get(c.upper()) for w, p in (("attacker", pa), ("victim", pv)) for c in "xyz"}))
        self.kills = pl.DataFrame(K, infer_schema_length=None)

    @staticmethod
    def clouds(start, end, life):
        out = []
        for s in start:
            e = next((q["tick"] for q in end if q["entityid"] == s["entityid"] and q["tick"] > s["tick"]), None)
            out.append(dict(start_tick=s["tick"], end_tick=min(e or 10 ** 9, s["tick"] + life), x=s["x"], y=s["y"], z=s["z"]))
        return pl.DataFrame(out, schema=dict(start_tick=pl.Int64, end_tick=pl.Int64, x=pl.Float64, y=pl.Float64, z=pl.Float64))

    def snapshots(self, ticks):
        x = self.x.filter(pl.col("tick").is_in(ticks) & (pl.col("sid") > 0))
        inv = [i or [] for i in x["inventory"].to_list()]
        n = lambda *w: pl.Series([sum(i in w for i in v) for v in inv], dtype=pl.Int32)
        return x.select("tick", pl.col("sid").alias("steamid"), pl.col("team_num").cast(pl.Int32).replace_strict(SIDE, default=None, return_dtype=pl.String).alias("side"),
                        *(pl.col(a).alias(b) for a, b in COLS.items()),
                        pl.Series("primary_weapon", [next((GUN[i] for i in v if i in GUN), None) for v in inv], dtype=pl.String),
                        pl.col("active_weapon_name").replace_strict({**GUN, **OTHER}, default=None, return_dtype=pl.String).alias("active_weapon"),
                        n("Smoke Grenade").alias("smoke_grenades"), n("Flashbang").alias("flashbangs"), n("High Explosive Grenade").alias("he_grenades"),
                        n("Molotov", "Incendiary Grenade").alias("fire_grenades"), n("C4 Explosive", "C4").alias("has_bomb"))

    def spotted(self, ticks):
        x = self.x.filter(pl.col("tick").is_in(ticks))
        seen = {(t, s): {number(b) for b in by} for t, s, by in x.select("tick", "sid", "approximate_spotted_by").iter_rows() if by}
        k = x.filter((pl.col("comp_rank_type") == 11) & (pl.col("rank") > 0)).group_by("sid").agg(pl.col("rank").first())
        return seen, int(k["rank"].mean()) if len(k) >= 5 else None, None


def one(name, out, sealed=False):
    src = f"{REPO}/{name}"
    refuse_sealed(src + ".parquet", sealed)
    with tempfile.TemporaryDirectory() as t:
        for e in ("json", "parquet"):
            subprocess.run(["curl", "-sfL", "--retry", "5", "-o", f"{t}/m.{e}", f"https://huggingface.co/datasets/{REPO}/resolve/main/{name}.{e}"], check=True)
        d = Tables(f"{t}/m.parquet", f"{t}/m.json")
    return build(d, d.spotted, out, src, series=name.replace("/", "-"), level="ranked", match=name.replace("/", "-"))


if __name__ == "__main__":
    a = [x for x in sys.argv[1:] if x != "--sealed"]
    if a[0] != "all":
        try:
            print(a[1], one(a[0], a[1], "--sealed" in sys.argv), "rounds")
        except NoRounds as e:
            sys.exit(f"SKIPPED {a[0]}: {e}")
    else:
        from concurrent.futures import ThreadPoolExecutor

        def run(n):
            o = f"{a[1]}/no_cheater_{n}.npz"
            if os.path.exists(o):
                return "done"
            r = subprocess.run([sys.executable, __file__, f"no_cheater_present/{n}", o], capture_output=True, text=True, env={**os.environ, "POLARS_MAX_THREADS": "2"})
            return r.stdout.strip() or (r.stderr.strip().splitlines() or ["?"])[-1]
        with ThreadPoolExecutor(int(a[2])) as ex:
            for n, r in enumerate(ex.map(run, range(478)), 1):
                print(n, r, flush=True)
