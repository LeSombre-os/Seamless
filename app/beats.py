"""Grille de beats, BPM et plan de synchronisation — numpy + stdlib, sans librosa.

Tout part de l'enveloppe RMS 100 Hz déjà calculée par `app.engine.analyze`
(import paresseux : engine importera ce module, l'import module-level ferait un cycle).
Chaîne : flux positif de l'enveloppe -> autocorrélation FFT (période) -> repli
half/double dans [70, 180) -> score de phase au centième de BPM -> downbeats 1/4
par énergie d'attaque. Cache RAM LRU + `data/beats.json` atomique (mtime + taille).
Aucune exception ne sort de l'API publique : une piste illisible donne bpm None.
"""
import json, os, threading
from collections import OrderedDict
from typing import TypedDict

import numpy as np

_HZ = 100.0                        # enveloppe engine : 1 valeur / 10 ms
_LO, _HI = 70.0, 180.0             # plage BPM contractuelle
_FOLD_LO, _FOLD_HI = 55.0, 220.0   # recherche native, repliée ensuite vers [_LO, _HI)
_PRIOR_C, _PRIOR_S = 122.0, 0.42   # prior log-gaussien doux : départage les octaves in-range
_RAM_MAX = 64                      # ~1 Ko de beats par morceau -> quelques Mo au pire
_LOCK = threading.Lock()
_RAM: OrderedDict = OrderedDict()  # path -> ((mtime, size), BeatInfo)
_DISK: dict = {}                   # data_dir -> contenu de beats.json (chargé à la demande)


class BeatInfo(TypedDict):
    path: str
    bpm: float | None              # replié dans [70, 180)
    confidence: float              # 0..1
    beats: list[float]             # temps source (s), croissants, sur la partie audible
    downbeats: list[float]         # sous-ensemble de beats (1 sur 4)
    duration: float
    cue_in: float
    cue_out: float


def _empty(path: str, duration: float = 0.0, cue_in: float = 0.0,
           cue_out: float = 0.0) -> BeatInfo:
    return BeatInfo(path=path, bpm=None, confidence=0.0, beats=[], downbeats=[],
                    duration=float(duration), cue_in=float(cue_in),
                    cue_out=float(cue_out))


def _stat(path: str):
    try:
        st = os.stat(path)
        return (float(st.st_mtime), int(st.st_size))
    except Exception:
        return None


# ---------------------------------------------------------------- détection

def _onset(env) -> np.ndarray:
    """Force d'attaque : env RMS -> sqrt (dynamique) -> moyenne 60 ms -> flux positif 30 ms.

    Le lissage 60 ms est un point de calibration : sur un master club très dense
    (le RMS oscille à l'échelle 10 ms), un flux à 10 ms ne voit que du bruit et la
    grille colle mal ; lissé 60 ms, le kick ressort (Deep Down : 180 BPM/conf 0,03
    avant -> 91 BPM/conf 0,74 après). Sortie même longueur que l'entrée.
    """
    e = np.sqrt(np.maximum(np.asarray(env, np.float32), 0.0))
    if e.size < 8:
        return np.zeros(e.size, np.float32)
    e = np.convolve(e, np.ones(6, np.float32) / 6.0, mode="same")
    return np.pad(np.maximum(e[3:] - e[:-3], 0.0), (3, 0)).astype(np.float32)


def _ac(o: np.ndarray) -> np.ndarray | None:
    """Autocorrélation normalisée (FFT, non biaisée par le recouvrement), lags en frames."""
    n = o.size
    if n < int(2 * _HZ):
        return None
    x = o.astype(np.float64) - float(o.mean())
    size = 1 << int(np.ceil(np.log2(2 * n)))
    f = np.fft.rfft(x, size)
    raw = np.fft.irfft(f * np.conj(f), size)[:n]
    ac = raw / np.arange(n, 0, -1, dtype=np.float64)   # (n - lag) points seulement
    if ac[0] <= 1e-12:
        return None
    return ac / ac[0]


def _comb(ac: np.ndarray, bpms: np.ndarray) -> np.ndarray:
    """Score de peigne : ac au beat + harmoniques 1/2, 1/3, 1/4 (poids décroissants)."""
    lags = _HZ * 60.0 / bpms
    score = np.zeros(bpms.shape, np.float64)
    for k, w in ((1, 1.0), (2, 0.5), (3, 0.34), (4, 0.25)):
        L = lags * k
        ok = L < ac.size - 1
        i = np.minimum(L.astype(np.int64), ac.size - 2)
        v = ac[i] * (1.0 - (L - i)) + ac[i + 1] * (L - i)
        score += np.where(ok, v * w, 0.0)
    return score


def _grid(o: np.ndarray, bpm: float, bins: int = 16):
    """Meilleure phase pour un BPM : (phase en s, couverture 0..1, force moyenne/beat).

    Couverture = part de l'énergie d'attaque tombant sur la grille. C'est elle qui
    départage les octaves (une grille 87 sur un morceau 174 ne capte qu'un beat sur
    deux, une grille fausse à 116 « colle » mal) ; la moyenne sert au raffinement local.
    """
    n, P = o.size, 60.0 / bpm
    kmax = int(n / (_HZ * P)) + 1
    if kmax < 2:
        return 0.0, 0.0, 0.0
    ks = np.arange(kmax, dtype=np.float64) * P
    phis = np.arange(bins, dtype=np.float64) * (P / bins)
    idx = np.rint((phis[:, None] + ks[None, :]) * _HZ).astype(np.int64)
    ok = idx < n
    v = np.where(ok, o[np.minimum(idx, n - 1)], 0.0)
    sums = v.sum(axis=1)
    j = int(np.argmax(sums))
    total = max(float(o.sum()), 1e-9)
    mean = float(sums[j] / max(int(ok[j].sum()), 1))
    return float(phis[j]), float(sums[j] / total), mean


def _confidence(o: np.ndarray, bpm: float, phi: float, ac: np.ndarray) -> float:
    """0..1 : concentration de phase des attaques + périodicité au lag du beat.

    R (résultante circulaire) vaut ~0,9 sur des clics, 0,3-0,6 sur du vrai 4/4,
    ~0 sur du bruit. Calibré pour que 0,25 sépare le rythme exploitable du reste.
    """
    th = o > max(float(o.max()) * 0.15, 1e-6)
    if not th.any():
        return 0.0
    t = np.nonzero(th)[0] / _HZ
    ph = ((t - phi) / (60.0 / bpm)) % 1.0
    w = o[th].astype(np.float64)
    R = float(abs((w * np.exp(2j * np.pi * ph)).sum()) / w.sum())
    lag = 60.0 * _HZ / bpm
    i = int(lag)
    per = 0.0
    if 0 <= i < ac.size - 1:
        per = float(ac[i] * (1.0 - (lag - i)) + ac[i + 1] * (lag - i))
    per = max(per, 0.0)
    return float(np.clip(0.5 * R / 0.62 + 0.5 * min(per / 0.40, 1.0), 0.0, 1.0))


def _tempo(o: np.ndarray):
    """(bpm replié, confiance, phase s) ; bpm None si aucune périodicité."""
    ac = _ac(o)
    if ac is None or not np.any(o > 0):
        return None, 0.0, 0.0
    bpms = np.arange(_FOLD_LO, _FOLD_HI + 1e-9, 0.25)
    folded = np.where(bpms < _LO, bpms * 2.0,
                      np.where(bpms >= _HI, bpms / 2.0, bpms))
    score = _comb(ac, bpms)
    cands: list[float] = []
    for i in np.argsort(score)[::-1]:              # top périodes distinctes (pas un octave)
        f = float(folded[i])
        if all(abs(f - c) > 1.5 for c in cands):
            cands.append(f)
        if len(cands) >= 10:
            break
    best = (-1.0, cands[0], 0.0)
    for bpm in cands:                              # octave : la grille qui capte le mieux
        phi, cov, _ = _grid(o, bpm)
        w = np.exp(-0.5 * (np.log(bpm / _PRIOR_C) / _PRIOR_S) ** 2) ** 0.35
        if cov * w > best[0]:
            best = (cov * w, bpm, phi)
    _, bpm, phi = best
    best_m = -1.0
    for step, span in ((0.1, 0.8), (0.01, 0.12)):        # grossier puis fin (dérive 5 min)
        for cand in np.arange(max(_LO, bpm - span), min(_HI - 0.005, bpm + span) + step * 0.5,
                              step):
            p, _, m = _grid(o, float(cand))
            if m > best_m:
                bpm, phi, best_m = float(cand), p, m
    return bpm, _confidence(o, bpm, phi, ac), phi


def _downbeats(o: np.ndarray, beats: list[float], offset: float) -> list[float]:
    """1 beat sur 4 : la position dans la mesure dont l'énergie d'attaque est max."""
    if len(beats) < 4:
        return list(beats[:1])
    idx = np.rint((np.asarray(beats, np.float64) - offset) * _HZ).astype(np.int64)
    e = np.zeros(len(idx), np.float64)
    for d in range(-2, 5):                       # ±20 ms .. +40 ms autour du beat
        j = idx + d
        ok = (j >= 0) & (j < o.size)
        e += np.where(ok, o[np.clip(j, 0, o.size - 1)], 0.0)
    means = [float(e[p::4].mean()) if e[p::4].size else -1.0 for p in range(4)]
    p = int(np.argmax(means))
    return beats[p::4]


def _compute(path: str, data_dir: str, ffmpeg, sig) -> BeatInfo:
    from .engine import analyze as engine_analyze          # cycle : import dans la fonction
    a = (engine_analyze(path, data_dir=data_dir) if ffmpeg is None
         else engine_analyze(path, ffmpeg, data_dir=data_dir))
    dur = float(a.get("duration") or 0.0)
    cue_in = float(a.get("cue_in") or 0.0)
    cue_out = float(a.get("cue_out") or 0.0)
    env = a.get("envelope")
    env = np.asarray(env if env is not None else [], np.float32)
    info = _empty(path, dur, cue_in, cue_out)
    if env.size < int(2 * _HZ) or cue_out <= cue_in:
        return info
    i0 = min(max(int(round(cue_in * _HZ)), 0), env.size)
    i1 = min(max(int(round(cue_out * _HZ)), i0), env.size)
    o = _onset(env[i0:i1])
    bpm, conf, phi = _tempo(o)
    if bpm is None:
        return info
    P, offset = 60.0 / bpm, i0 / _HZ
    kmax = int((o.size / _HZ - phi) / P)
    beats = [round(offset + phi + k * P, 4) for k in range(kmax + 1)]
    beats = [b for b in beats if cue_in - 1e-3 <= b <= cue_out + 1e-3]
    info.update(bpm=float(bpm), confidence=float(conf), beats=beats,
                downbeats=_downbeats(o, beats, offset))
    return info


# ---------------------------------------------------------------- cache

def _remember(path: str, sig, info: BeatInfo) -> None:
    """Écrit dans le LRU (appelant tient _LOCK)."""
    _RAM[path] = (sig, info)
    _RAM.move_to_end(path)
    while len(_RAM) > _RAM_MAX:
        _RAM.popitem(last=False)


def _disk(data_dir: str) -> dict:
    d = _DISK.get(data_dir)
    if d is None:
        try:
            with open(os.path.join(data_dir, "beats.json")) as f:
                d = json.load(f)
        except Exception:
            d = {}
        _DISK[data_dir] = d if isinstance(d, dict) else {}
    return _DISK[data_dir]


def _pack(info: BeatInfo, sig) -> dict:
    q = lambda xs: [round(float(x), 3) for x in xs]      # 1 ms : suffisant pour une grille
    return {"mtime": sig[0], "size": sig[1], "bpm": info["bpm"],
            "confidence": round(float(info["confidence"]), 4),
            "beats": q(info["beats"]), "downbeats": q(info["downbeats"]),
            "duration": round(float(info["duration"]), 3),
            "cue_in": round(float(info["cue_in"]), 4),
            "cue_out": round(float(info["cue_out"]), 4)}


def _unpack(path: str, e: dict) -> BeatInfo | None:
    try:
        bpm = e.get("bpm")
        return BeatInfo(path=path, bpm=None if bpm is None else float(bpm),
                        confidence=float(e.get("confidence") or 0.0),
                        beats=[float(x) for x in e.get("beats") or []],
                        downbeats=[float(x) for x in e.get("downbeats") or []],
                        duration=float(e.get("duration") or 0.0),
                        cue_in=float(e.get("cue_in") or 0.0),
                        cue_out=float(e.get("cue_out") or 0.0))
    except Exception:
        return None


def _save(data_dir: str, d: dict) -> None:
    """Atomique et tolérant (disque plein/lecture seule : on garde la RAM)."""
    try:
        os.makedirs(data_dir, exist_ok=True)
        full = os.path.join(data_dir, "beats.json")
        tmp = full + ".tmp"
        with open(tmp, "w") as f:
            json.dump(d, f)
        os.replace(tmp, full)
    except Exception:
        pass


def cached(path: str) -> BeatInfo | None:
    """Lookup RAM pur : aucune I/O, sûr depuis le thread mixeur."""
    key = str(path)
    with _LOCK:
        hit = _RAM.get(key)
        if hit is None:
            return None
        _RAM.move_to_end(key)
        return dict(hit[1])


def clear_cache() -> None:
    with _LOCK:
        _RAM.clear()
        _DISK.clear()


def analyze_beats(path: str, *, data_dir: str = "data",
                  ffmpeg: str | None = None, force: bool = False) -> BeatInfo:
    """Analyse (ou cache) la grille ; ne lève jamais, retourne un BeatInfo vide en échec."""
    key = str(path)
    sig = _stat(key)
    if sig is None:
        return _empty(key)
    info: BeatInfo | None = None
    try:
        if not force:
            with _LOCK:
                hit = _RAM.get(key)
                if hit is not None and hit[0] == sig:
                    _RAM.move_to_end(key)
                    return dict(hit[1])
                e = _disk(data_dir).get(key)
                if isinstance(e, dict) and (e.get("mtime"), e.get("size")) == sig:
                    info = _unpack(key, e)
                    if info is not None:
                        _remember(key, sig, info)
                        return dict(info)
        info = _compute(key, data_dir, ffmpeg, sig)
    except Exception:
        info = _empty(key)
    try:
        with _LOCK:
            _remember(key, sig, info)
            d = _disk(data_dir)
            d[key] = _pack(info, sig)
            _save(data_dir, d)
    except Exception:
        pass
    return dict(info)


# ---------------------------------------------------------------- plan de sync

def plan_sync(out: BeatInfo, incoming: BeatInfo, *, nominal_fade_start: float,
              fade_len: float, out_start: float, out_atempo: float = 1.0,
              max_stretch: float = 0.08, min_confidence: float = 0.25) -> dict | None:
    """Cale fin de fondu (sortante) et début (entrante) sur des beats ; None = repli.

    Sortante : `nominal_fade_start` et `out_start` en SOURCE, `fade_start` rendu en
    PLAYBACK (l'horloge du moteur) via `out_start + (beat - out_start) / out_atempo`.
    Entrante : `start` en SOURCE. `atempo = bpm_out * out_atempo / bpm_in` ; les deux
    boucles ont alors le même BPM, donc les beats coïncident pendant tout le fondu.

    Downbeats d'abord (1 beat sur 4, énergie max) : le kick fort tombe sur la fin de
    la sortante, donc il s'entend. Repli sur les beats quand aucun downbeat n'est
    assez proche (grille courte, intro, cache d'une version antérieure).
    """
    try:
        b_out, b_in = out.get("bpm"), incoming.get("bpm")
        if not b_out or not b_in:
            return None
        if min(out.get("confidence") or 0.0, incoming.get("confidence") or 0.0) < min_confidence:
            return None
        beats_o, beats_i = list(out.get("beats") or []), list(incoming.get("beats") or [])
        if not beats_o or not beats_i:
            return None
        fade_len = float(fade_len)
        if fade_len <= 0:
            return None
        out_atempo = float(out_atempo) if float(out_atempo or 0) > 0 else 1.0
        max_stretch = max(float(max_stretch), 0.0)
        bpm_out = float(b_out) * out_atempo
        atempo = bpm_out / float(b_in)
        if not (1.0 / (1.0 + max_stretch) <= atempo <= 1.0 + max_stretch):
            return None
        P_out = 60.0 / float(b_out)
        out_end = float(out.get("cue_out") or out.get("duration") or 0.0)
        in_end = float(incoming.get("cue_out") or incoming.get("duration") or 0.0)
        lo = float(nominal_fade_start) - 0.75 * P_out - 1e-3
        hi = out_end - fade_len * out_atempo + 1e-3   # fade entier avant cue_out
        cands = [b for b in (out.get("downbeats") or []) if lo <= b <= hi]
        if not cands:
            cands = [b for b in beats_o if lo <= b <= hi]
        if not cands:
            return None
        beat = min(cands, key=lambda b: abs(b - nominal_fade_start))
        start_src = float(out_start)
        if beat < start_src - 1e-3:
            return None
        fade_start = start_src + (beat - start_src) / out_atempo
        cue_in = float(incoming.get("cue_in") or 0.0)
        p_in = 60.0 / float(b_in)
        starts = [b for b in beats_i if b >= cue_in - 1e-3]
        dbs = [b for b in (incoming.get("downbeats") or []) if b >= cue_in - 1e-3]
        if not starts and not dbs:
            return None
        db = min(dbs) if dbs else None
        if db is not None and db - cue_in <= 2.0 * p_in:
            start = db                                   # temps fort : kick audible d'entrée
        elif starts and min(starts) - cue_in <= 1.5 * p_in:
            # ponytail: calibrage réel -> 1,5 beat d'intro toléré (0,75 refusait des
            # paires valides 128/124 avec cue_in 0,19 et premier beat 0,64). Au-delà,
            # on sauterait une vraie intro : repli crossfade classique.
            start = min(starts)
        else:
            return None
        if in_end and start + fade_len * atempo > in_end + 1e-3:
            return None                                  # entrante trop courte pour le fondu
        return {"fade_start": float(fade_start), "start": float(start),
                "atempo": float(atempo), "stretch": float(atempo - 1.0),
                "bpm_out": float(bpm_out), "bpm_in": float(b_in)}
    except Exception:
        return None
