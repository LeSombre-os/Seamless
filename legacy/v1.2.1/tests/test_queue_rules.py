"""Tests purs de app/queue_rules.py — aucune I/O, rng seedé (déterministe)."""
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from app.queue_rules import build_queue


def bank_of(artists, per=2):
    """Un dossier (album) distinct par morceau -> la règle 'même dossier' ne gêne pas."""
    return [{"path": f"/lib/{a}/album-{i}/{a}-{i}.mp3", "artist": a,
             "title": f"{a}-{i}", "dur": 60.0}
            for a in artists for i in range(per)]


def artists_of(paths):
    return [p.split("/")[2] for p in paths]


def test_count_and_no_duplicate():
    bank = bank_of("abcdef", per=2)                       # 12 morceaux
    q = build_queue(bank, 5, rng=random.Random(1))
    assert len(q) == 5                                    # count respecté
    assert len(set(q)) == 5                               # aucun doublon
    q = build_queue(bank, 50, rng=random.Random(2))       # plus que le vivier
    assert len(q) == 12 and len(set(q)) == 12             # tout, une seule fois
    assert build_queue(bank, 0) == []


def test_queue_paths_never_repeated():
    bank = bank_of("abcdef", per=2)
    taken = [bank[0]["path"], bank[3]["path"]]
    q = build_queue(bank, 20, queue_paths=taken, rng=random.Random(3))
    assert len(q) == 10 and not set(q) & set(taken)       # file existante exclue
    assert len(set(q)) == len(q)


def test_never_two_same_artist_in_a_row():
    bank = bank_of("AB", per=3)                           # 2 artistes x 3
    for seed in range(5):
        q = build_queue(bank, 6, rng=random.Random(seed))
        a = artists_of(q)
        assert len(q) == 6
        assert all(x != y for x, y in zip(a, a[1:]))      # jamais consécutif
    # vivier mono-artiste : relâchement total, jamais de crash ni de doublon
    solo = bank_of("S", per=4)
    q = build_queue(solo, 4, rng=random.Random(0))
    assert len(q) == 4 and len(set(q)) == 4


def test_artist_spacing_three_positions():
    bank = bank_of("ABC", per=3)                          # 3 artistes x 3
    for seed in range(5):
        q = build_queue(bank, 6, rng=random.Random(seed))
        assert len(q) == 6
        for a in "ABC":
            pos = [i for i, p in enumerate(q) if p.split("/")[2] == a]
            assert all(y - x >= 3 for x, y in zip(pos, pos[1:])), (seed, a, pos)


def test_history_avoided_then_relaxed():
    bank = bank_of("ABCD", per=1)
    hist = [bank[0]["path"], bank[1]["path"]]             # plus récent en premier
    q = build_queue(bank, 2, history=hist, rng=random.Random(4))
    assert set(q) == {bank[2]["path"], bank[3]["path"]}   # l'historique est évité
    q = build_queue(bank, 4, history=hist, rng=random.Random(4))
    assert len(q) == 4 and set(q) == {r["path"] for r in bank}   # puis relâché


def test_folder_not_twice_in_a_row():
    # 2 albums, 3 morceaux chacun, 2 artistes distincts : le dossier est le critère
    bank = [{"path": f"/lib/art/{alb}/{i}.mp3", "artist": f"art{i}", "dur": 60.0}
            for alb in ("a1", "a2") for i in range(3)]
    q = build_queue(bank, 4, rng=random.Random(5))
    folders = [Path(p).parent.name for p in q]
    assert all(x != y for x, y in zip(folders, folders[1:]))      # pas 2x le même album
    # artiste vide -> clé = nom du dossier parent (même dossier = même "artiste")
    rows = [{"path": f"/z/{d}/{n}.mp3", "artist": "", "dur": 1.0}
            for d in ("d1", "d2", "d3") for n in ("x", "y")]
    q = build_queue(rows, 4, rng=random.Random(6))
    assert len(q) == 4 and len(set(q)) == 4
    assert all(x != y for x, y in zip(q, q[1:]))


def test_empty_and_bad_bank():
    assert build_queue([], 10) == []
    assert build_queue(None, 3) == []
    assert build_queue([{"no_path": 1}, "junk"], 3) == []


# ---------- v1.2 : piste en cours / préférence BPM --------------------------

def test_current_excluded_from_queue():
    bank = bank_of("abcdef", per=2)
    current = bank[0]["path"]
    q = build_queue(bank, 50, current=current, rng=random.Random(7))
    assert current not in q
    assert len(q) == len(bank) - 1 and len(set(q)) == len(q)
    # current déjà présent dans la file : exclusion + pas de doublon
    q = build_queue(bank, 50, queue_paths=[current], current=current,
                    rng=random.Random(7))
    assert current not in q and len(q) == len(bank) - 1


def test_bpm_preference_compatible_then_unknown_then_incompatible():
    bank = bank_of("abcde", per=1)
    cur, ok1, ok2, unk, bad = [r["path"] for r in bank]
    bpm = {cur: 120.0, ok1: 118.0, ok2: 122.0, bad: 160.0}   # unk absent = BPM inconnu
    q = build_queue(bank, 4, current=cur, bpm_map=bpm, beat_sync=True,
                    rng=random.Random(11))
    assert set(q[:2]) == {ok1, ok2}          # compatibles ±8 % d'abord
    assert q[2] == unk                       # puis BPM inconnu
    assert q[3] == bad                       # incompatible en dernier, jamais exclu


def test_bpm_tolerance_is_eight_percent():
    bank = bank_of("abc", per=1)
    cur, near, far = [r["path"] for r in bank]
    bpm = {cur: 120.0, near: 129.0, far: 130.0}   # 7.5 % compatible, 8.33 % non
    for seed in range(10):
        q = build_queue(bank, 2, current=cur, bpm_map=bpm, beat_sync=True,
                        rng=random.Random(seed))
        assert q[0] == near, seed

    # vivier uniquement incompatible / inconnu : on remplit quand même
    bank = bank_of("abc", per=1)
    cur, x, y = [r["path"] for r in bank]
    q = build_queue(bank, 2, current=cur, beat_sync=True,
                    bpm_map={cur: 120.0, x: 160.0, y: 180.0},
                    rng=random.Random(3))
    assert set(q) == {x, y}


def test_no_bpm_never_excludes_a_track():
    bank = bank_of("abc", per=2)             # 6 inconnus, seul current a un BPM
    cur = bank[0]["path"]
    q = build_queue(bank, 6, current=cur, beat_sync=True,
                    bpm_map={cur: 128.0}, rng=random.Random(4))
    assert len(q) == 5 and set(q) == {r["path"] for r in bank[1:]}


def test_unchanged_without_beat_sync_or_bpm_map():
    bank = bank_of("abcdef", per=2)
    taken, current = [bank[3]["path"]], bank[0]["path"]
    bpm = {r["path"]: 100.0 + i for i, r in enumerate(bank)}
    base = build_queue(bank, 8, queue_paths=taken, current=current,
                       rng=random.Random(21))
    assert build_queue(bank, 8, queue_paths=taken, current=current, rng=random.Random(21),
                       bpm_map=bpm, beat_sync=False) == base
    assert build_queue(bank, 8, queue_paths=taken, current=current, rng=random.Random(21),
                       beat_sync=True, bpm_map=None) == base
    assert build_queue(bank, 8, queue_paths=taken, current=current, rng=random.Random(21),
                       beat_sync=True, bpm_map={}) == base


def test_empty_pool_with_current_and_queue():
    bank = bank_of("ab", per=1)
    assert build_queue([], 5, beat_sync=True, bpm_map={"x": 120.0}) == []
    assert build_queue(bank, 5, current=bank[0]["path"],
                       queue_paths=[bank[1]["path"]], beat_sync=True,
                       bpm_map={"x": 120.0}) == []
    assert build_queue(bank, 5, queue_paths=[r["path"] for r in bank],
                       beat_sync=True, bpm_map={bank[0]["path"]: 120.0}) == []
