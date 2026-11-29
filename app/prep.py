"""Pré-analyse de fond : BPM/grille des prochaines pistes, sans bloquer le serveur.

Un seul thread daemon. `update()` est coalescé (le dernier appel gagne) : le worker
relit la liste voulue entre deux pistes, donc une rafale de mutations de file ne
lance jamais deux analyses concurrentes. `info()`/`transition()` sont RAM pures —
sûrs depuis le thread serveur et le snapshot (`/api/state`).
"""
import threading

from . import beats
from .engine import analyze

MAX_STRETCH = 0.08          # écart BPM acceptable pour un fondu synchronisé
MIN_CONFIDENCE = 0.25       # sous ce seuil, pas de grille exploitable


class Prep:
    """File d'analyse : queue[0..lookahead-1], puis la piste en cours."""

    def __init__(self, data_dir="data", lookahead=4):
        self._data = data_dir
        self._look = max(int(lookahead), 1)
        self._cv = threading.Condition()
        self._want = None            # liste à traiter (None : rien de neuf)
        self._gen = 0                # génération : une liste plus récente annule l'ancienne
        self._infos: dict = {}       # path -> {"bpm","confidence","ready"} (RAM)
        self._stop = False
        self._th = threading.Thread(target=self._run, daemon=True, name="seamless-prep")
        self._th.start()

    # ---------------- API ---------------------------------------------
    def update(self, current, queue) -> None:
        """Priorités : queue[0], queue[1..lookahead], puis la piste en cours."""
        try:
            q = [p for p in (queue or []) if isinstance(p, str) and p]
            targets = list(dict.fromkeys(q[:self._look] + ([current] if isinstance(current, str)
                                                           and current else [])))
        except Exception:
            return
        with self._cv:
            self._gen += 1
            self._want = targets
            self._cv.notify()

    def info(self, path) -> dict | None:
        """{"bpm","confidence","ready"} si analysé (RAM pure, jamais d'I/O)."""
        key = str(path or "")
        if not key:
            return None
        with self._cv:
            hit = self._infos.get(key)
        if hit is not None:
            return dict(hit)
        b = beats.cached(key)                 # déjà analysé par le moteur ? (LRU RAM)
        if b is None:
            return None
        info = {"bpm": b.get("bpm"), "confidence": float(b.get("confidence") or 0.0),
                "ready": True}
        with self._cv:
            self._infos.setdefault(key, info)
        return dict(info)

    def transition(self, a, b) -> dict | None:
        """Compatibilité BPM de a -> b : {"ok","stretch"} ; None si pas encore analysé."""
        if not a or not b or a == b:
            return None
        ia, ib = self.info(a), self.info(b)
        if not ia or not ib or not ia.get("bpm") or not ib.get("bpm"):
            return None
        if min(ia.get("confidence") or 0.0, ib.get("confidence") or 0.0) < MIN_CONFIDENCE:
            return None
        stretch = float(ia["bpm"]) / float(ib["bpm"]) - 1.0
        return {"ok": abs(stretch) <= MAX_STRETCH, "stretch": round(stretch, 4)}

    def shutdown(self) -> None:
        with self._cv:
            self._stop = True
            self._cv.notify_all()
        if self._th is not threading.current_thread():
            self._th.join(timeout=0.1)        # analyse en cours : thread daemon, jamais bloquant

    # ---------------- worker ------------------------------------------
    def _run(self):
        while True:
            with self._cv:
                while self._want is None and not self._stop:
                    self._cv.wait()
                if self._stop:
                    return
                gen, paths = self._gen, list(self._want or [])
                self._want = None
            for p in paths:
                with self._cv:
                    if self._stop:
                        return
                    if gen != self._gen:      # file changée : on repart de la nouvelle liste
                        break
                if self.info(p) is not None:
                    continue                  # déjà analysé (cache disque/RAM)
                try:
                    analyze(p, data_dir=self._data)
                    b = beats.analyze_beats(p, data_dir=self._data)
                    info = {"bpm": b.get("bpm"),
                            "confidence": float(b.get("confidence") or 0.0), "ready": True}
                except Exception:
                    continue                  # piste illisible : jamais tuer le worker
                with self._cv:
                    self._infos[p] = info
