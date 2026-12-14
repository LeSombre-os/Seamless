"""Tests DSP beats — WAV de clics synthétiques, aucune dépendance à un device audio.

Clics façon kick (sinus 70 Hz amorti) : l'enveloppe RMS 100 Hz de engine.analyze voit
une attaque nette par beat, donc BPM/phase/grille sont vérifiables analytiquement.
Les cas plan_sync hors ratio ou à confiance faible testent les replis du contrat v1.2.
"""
import json, sys, wave
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import numpy as np
import pytest

import app.beats as beats
from app.beats import analyze_beats, cached, clear_cache, plan_sync

SR = 22050
CLICK_DUR = 0.06


def make_clicks(path, bpm=120.0, dur=20.0, sr=SR):
    """WAV mono de clics 4/4 (downbeat plus fort) ; le premier clic tombe à t=0."""
    n = int(dur * sr)
    s = np.zeros(n, np.float32)
    t = np.arange(int(CLICK_DUR * sr)) / sr
    hit = (0.7 * np.sin(2 * np.pi * 70 * t) * np.exp(-t * 55)).astype(np.float32)
    P, k = 60.0 / bpm, 0
    while k * P < dur - CLICK_DUR:
        i = int(round(k * P * sr))
        amp = 1.0 if k % 4 == 0 else 0.65          # accent toutes les 4 noires
        m = min(len(hit), n - i)
        s[i:i + m] += amp * hit[:m]
        k += 1
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(sr)
        w.writeframes((np.clip(s, -1, 1) * 32000).astype(np.int16).tobytes())


def manual(bpm=120.0, conf=0.9, cue_in=0.0, cue_out=30.0, beats_list=None):
    """BeatInfo minimal fourni à la main (plan_sync ne lit que des champs)."""
    n = int(cue_out * bpm / 60.0) + 1
    bl = beats_list if beats_list is not None else [round(i * 60.0 / bpm, 4) for i in range(n)]
    return {"path": "x", "bpm": bpm, "confidence": conf, "beats": bl,
            "downbeats": bl[::4], "duration": cue_out, "cue_in": cue_in,
            "cue_out": cue_out}


@pytest.fixture(autouse=True)
def _fresh():
    clear_cache()
    yield
    clear_cache()


@pytest.mark.parametrize("bpm", [120.0, 128.0])
def test_bpm_grid_and_downbeats(tmp_path, bpm):
    p = tmp_path / "clicks.wav"
    make_clicks(p, bpm=bpm)
    r = analyze_beats(str(p), data_dir=str(tmp_path))
    assert r["bpm"] == pytest.approx(bpm, abs=1.5)
    assert r["confidence"] > 0.5
    assert r["duration"] == pytest.approx(20.0, abs=0.2)
    assert 0.0 <= r["cue_in"] <= 0.1 and r["cue_out"] > 19.0
    bs = r["beats"]
    assert len(bs) >= int(19.0 / (60.0 / bpm))          # couvre la partie audible
    assert bs == sorted(bs)
    assert r["cue_in"] - 1e-3 <= bs[0] and bs[-1] <= r["cue_out"] + 1e-3
    P = 60.0 / bpm
    assert max(abs((b - a) - P) for a, b in zip(bs, bs[1:])) < 0.01
    db = r["downbeats"]
    assert 8 <= len(db) <= len(bs) // 4 + 1
    assert all(d in bs for d in db)
    assert max(abs((b - a) - 4 * P) for a, b in zip(db, db[1:])) < 0.02


def test_plan_sync_on_real_grids(tmp_path):
    a, b = tmp_path / "a.wav", tmp_path / "b.wav"
    make_clicks(a, bpm=120.0)
    make_clicks(b, bpm=128.0)
    out = analyze_beats(str(a), data_dir=str(tmp_path))
    inc = analyze_beats(str(b), data_dir=str(tmp_path))
    plan = plan_sync(out, inc, nominal_fade_start=out["cue_out"] - 8.0, fade_len=8.0,
                     out_start=out["cue_in"])
    assert plan is not None
    # atempo = BPM effectif sortant / BPM entrant ; ici sortante non étirée
    assert plan["atempo"] == pytest.approx(120.0 / 128.0, abs=2e-3)
    assert plan["stretch"] == pytest.approx(plan["atempo"] - 1.0)
    assert plan["bpm_out"] == pytest.approx(out["bpm"])
    assert plan["bpm_in"] == pytest.approx(inc["bpm"])
    # fade_start est un beat de la sortante (out_atempo=1 -> playback == source)
    assert min(abs(x - plan["fade_start"]) for x in out["beats"]) < 1e-3
    # start est le premier beat de l'entrante (cue_in ~ 0)
    assert plan["start"] == pytest.approx(inc["beats"][0], abs=1e-3)
    assert plan["start"] <= inc["cue_in"] + 0.75 * 60.0 / inc["bpm"] + 1e-3
    # le fondu tient avant les cue_out
    assert plan["fade_start"] + 8.0 <= out["cue_out"] + 1e-3
    assert plan["start"] + 8.0 * plan["atempo"] <= inc["cue_out"] + 1e-3


def test_plan_sync_playback_conversion():
    """out_atempo != 1 : fade_start rendu en playback, beat source reconverti exactement."""
    out = manual(bpm=120.0, cue_out=40.0)
    inc = manual(bpm=120.0, cue_out=40.0)
    plan = plan_sync(out, inc, nominal_fade_start=20.0, fade_len=6.0,
                     out_start=2.0, out_atempo=0.95)
    assert plan is not None
    assert plan["atempo"] == pytest.approx(0.95)
    assert plan["bpm_out"] == pytest.approx(114.0)
    assert plan["fade_start"] == pytest.approx(2.0 + (20.0 - 2.0) / 0.95)
    src = 2.0 + (plan["fade_start"] - 2.0) * 0.95
    assert min(abs(x - src) for x in out["beats"]) < 1e-6       # beat source exact
    assert plan["start"] == pytest.approx(0.0)
    # cohérence source/playback : fin de fondu avant cue_out dans la même horloge
    assert plan["fade_start"] + 6.0 <= 2.0 + (40.0 - 2.0) / 0.95 + 1e-6


def test_plan_sync_prefers_downbeats():
    """Downbeats d'abord : le kick fort de l'entrante tombe sur la fin de la sortante.
    Sortante : 22,0 (downbeat) et non 20,5 (beat le plus proche de nominal_fade_start).
    Entrante : 2,3 (downbeat) et non 1,8 (premier beat après cue_in)."""
    out = manual(bpm=120.0, cue_out=40.0)
    inc = manual(bpm=120.0, cue_out=40.0, cue_in=1.5,
                 beats_list=[round(0.3 + 0.5 * i, 4) for i in range(80)])
    plan = plan_sync(out, inc, nominal_fade_start=20.4, fade_len=8.0, out_start=0.0)
    assert plan is not None
    assert plan["fade_start"] == pytest.approx(22.0, abs=1e-6)
    assert min(abs(plan["fade_start"] - x) for x in out["downbeats"]) < 1e-6
    assert plan["start"] == pytest.approx(2.3, abs=1e-6)
    assert min(abs(plan["start"] - x) for x in inc["downbeats"]) < 1e-6
    # sortante étirée : fade_start est en playback, le beat source reste un downbeat
    plan2 = plan_sync(out, inc, nominal_fade_start=20.4, fade_len=8.0,
                      out_start=2.0, out_atempo=0.95)
    assert plan2 is not None
    src = 2.0 + (plan2["fade_start"] - 2.0) * 0.95
    assert min(abs(src - x) for x in out["downbeats"]) < 1e-6
    assert plan2["start"] == pytest.approx(2.3, abs=1e-6)


def test_plan_sync_repli_sur_les_beats_sans_downbeats():
    """Downbeats absents (grille courte / cache v1.2) : repli sur les beats, comme avant."""
    out = manual(bpm=120.0, cue_out=40.0); out["downbeats"] = []
    inc = manual(bpm=120.0, cue_out=40.0, cue_in=1.5,
                 beats_list=[round(0.3 + 0.5 * i, 4) for i in range(80)])
    inc["downbeats"] = []
    plan = plan_sync(out, inc, nominal_fade_start=20.4, fade_len=8.0, out_start=0.0)
    assert plan is not None
    assert plan["fade_start"] == pytest.approx(20.5, abs=1e-6)
    assert plan["start"] == pytest.approx(1.8, abs=1e-6)


def test_plan_sync_tolerates_one_beat_intro():
    """Calibrage : premier beat entrant à 1,0 P de cue_in -> plan valide (pas None)."""
    out = manual(bpm=128.0, cue_out=40.0)
    inc = manual(bpm=124.0, cue_out=40.0, cue_in=0.2,
                 beats_list=[round(0.7 + 0.48387 * i, 4) for i in range(82)])
    plan = plan_sync(out, inc, nominal_fade_start=30.0, fade_len=8.0, out_start=0.0)
    assert plan is not None
    assert plan["start"] == pytest.approx(0.7, abs=1e-3)
    assert abs(plan["atempo"] - 128.0 / 124.0) < 2e-3


def test_plan_sync_refuses_out_of_range_and_weak():
    out = manual(bpm=120.0, cue_out=40.0)
    fast = manual(bpm=145.0, cue_out=40.0)
    assert plan_sync(out, fast, nominal_fade_start=30.0, fade_len=8.0, out_start=0.0) is None
    assert 120.0 / 145.0 < 1.0 / 1.08                            # bien hors des 8 %
    weak = manual(bpm=120.0, conf=0.10, cue_out=40.0)
    assert plan_sync(out, weak, nominal_fade_start=30.0, fade_len=8.0,
                     out_start=0.0) is None
    assert plan_sync(weak, out, nominal_fade_start=30.0, fade_len=8.0,
                     out_start=0.0) is None
    assert plan_sync({"bpm": None, "confidence": 0.9, "beats": [0.0]}, out,
                     nominal_fade_start=30.0, fade_len=8.0, out_start=0.0) is None


def test_plan_sync_refuses_bad_grids():
    out = manual(bpm=120.0, cue_out=40.0)
    # entrante trop courte pour un fondu de 8 s
    short = manual(bpm=120.0, cue_out=4.0)
    assert plan_sync(out, short, nominal_fade_start=30.0, fade_len=8.0,
                     out_start=0.0) is None
    # premier beat entrant trop loin de cue_in (> 1,5 beat de tolérance)
    late = manual(bpm=120.0, cue_out=40.0, cue_in=0.2, beats_list=[1.3 + 0.5 * i for i in range(80)])
    assert plan_sync(out, late, nominal_fade_start=30.0, fade_len=8.0,
                     out_start=0.0) is None
    # aucun beat sortant avec assez de place avant cue_out
    assert plan_sync(out, manual(bpm=120.0, cue_out=40.0), nominal_fade_start=39.0,
                     fade_len=8.0, out_start=0.0) is None
    # fade_len nul : pas de plan
    assert plan_sync(out, manual(bpm=120.0, cue_out=40.0), nominal_fade_start=30.0,
                     fade_len=0.0, out_start=0.0) is None


def test_cache_and_persistence(tmp_path):
    p = tmp_path / "clicks.wav"
    make_clicks(p, bpm=120.0)
    assert cached(str(p)) is None
    first = analyze_beats(str(p), data_dir=str(tmp_path))
    assert cached(str(p)) is not None
    disk = json.load(open(tmp_path / "beats.json"))
    assert str(p) in disk and disk[str(p)]["bpm"] == pytest.approx(first["bpm"])
    second = analyze_beats(str(p), data_dir=str(tmp_path))          # RAM
    assert second["bpm"] == first["bpm"]
    assert second["beats"] == first["beats"]
    assert second["confidence"] == first["confidence"]
    clear_cache()
    assert cached(str(p)) is None                                   # RAM pur, pas de disque
    third = analyze_beats(str(p), data_dir=str(tmp_path))           # relit beats.json
    assert third["bpm"] == pytest.approx(first["bpm"])
    assert third["beats"] == first["beats"]
    forced = analyze_beats(str(p), data_dir=str(tmp_path), force=True)
    assert forced["bpm"] == pytest.approx(first["bpm"], abs=0.05)


def test_never_raises_on_bad_input(tmp_path):
    missing = analyze_beats(str(tmp_path / "nope.mp3"), data_dir=str(tmp_path))
    assert missing["bpm"] is None and missing["confidence"] == 0.0
    assert missing["beats"] == [] and missing["downbeats"] == []
    bad = tmp_path / "bad.mp3"
    bad.write_bytes(b"garbage" * 4096)
    r = analyze_beats(str(bad), data_dir=str(tmp_path))
    assert r["bpm"] is None and r["beats"] == []
    assert analyze_beats(str(tmp_path), data_dir=str(tmp_path))["bpm"] is None
    # beats.json corrompu : relecture tolérante, nouvelle analyse sans crash
    (tmp_path / "beats.json").write_text("{not json")
    clear_cache()
    ok = tmp_path / "ok.wav"
    make_clicks(ok, bpm=120.0)
    r2 = analyze_beats(str(ok), data_dir=str(tmp_path))
    assert r2["bpm"] == pytest.approx(120.0, abs=1.5)
    assert json.load(open(tmp_path / "beats.json"))[str(ok)]["beats"]
