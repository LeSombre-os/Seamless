"""Dossiers VIRTUELS de la banque — data/library.json, atomique, jamais d'I/O musique.

Aucun fichier n'est déplacé sur disque : `tracks` mémorise pour chaque path son
dossier virtuel et son override d'auto-refill (True/False/None = hériter).
`orphans` garde les pistes disparues le temps de les réattribuer : un nouveau path de
même `(size, mtime)` UNIQUE récupère le dossier de l'orphelin (renommage/déplacement),
sinon il tombe dans `general`. L'orphelin n'est jamais consommé (copies) ; il expire
par TTL 30 j ou cap 500.
"""
import datetime, json, os, threading, time

GENERAL = "general"
MAX_FOLDERS = 40                 # general inclus
ORPHAN_TTL = 30 * 86400          # secondes
ORPHAN_CAP = 500

_LOCK = threading.RLock()        # mutations + écritures (reconcile -> prune réentrant)
_LAST: dict = {}                 # path library.json -> dernier contenu écrit (sans updated_at)


def new() -> dict:
    """Bibliothèque vide : general seul, aucun track."""
    return {"version": 1,
            "folders": [{"id": GENERAL, "name": "Général", "autofill": True}],
            "tracks": {}, "orphans": {}, "updated_at": None}


def path(data_dir="data") -> str:
    return os.path.join(data_dir, "library.json")


def _name(value):
    """Nom valide (1..40 après strip) ou None."""
    if not isinstance(value, str):
        return None
    n = value.strip()
    return n if 0 < len(n) <= 40 else None


def _entry(raw, fids=None) -> dict:
    """Entrée track/orphan normalisée ; dossier inconnu -> general, autofill bool|None."""
    e = {"folder": GENERAL, "autofill": None, "size": 0, "mtime": 0.0}
    if not isinstance(raw, dict):
        return e
    f = raw.get("folder")
    if isinstance(f, str) and (fids is None or f in fids):
        e["folder"] = f
    a = raw.get("autofill")
    if isinstance(a, bool) or a is None:
        e["autofill"] = a
    for k in ("size", "mtime"):
        v = raw.get(k)
        if isinstance(v, (int, float)) and not isinstance(v, bool):
            e[k] = v
    return e


def _norm(raw) -> dict:
    """Complète vers le schéma : general présent/en tête, références réparées."""
    lib = new()
    if not isinstance(raw, dict):
        return lib
    src = raw.get("folders")
    if isinstance(src, list):
        out, seen = [], set()
        for f in src:
            if not isinstance(f, dict):
                continue
            fid = f.get("id")
            if not isinstance(fid, str) or not fid or fid in seen:
                continue
            seen.add(fid)
            name = f.get("name")
            name = (name.strip()[:40] if isinstance(name, str) else "") or \
                ("Général" if fid == GENERAL else fid)
            a = f.get("autofill")
            out.append({"id": fid, "name": name,
                        "autofill": a if isinstance(a, bool) else fid == GENERAL})
        g = next((f for f in out if f["id"] == GENERAL), None)
        if g is None:
            out.insert(0, lib["folders"][0])
        else:
            out.remove(g)
            out.insert(0, g)
        lib["folders"] = out
    fids = {f["id"] for f in lib["folders"]}
    tr = raw.get("tracks")
    if isinstance(tr, dict):
        lib["tracks"] = {p: _entry(e, fids) for p, e in tr.items()
                         if isinstance(p, str) and p}
    orp = raw.get("orphans")
    if isinstance(orp, dict):
        for p, e in orp.items():
            if not (isinstance(p, str) and p):
                continue
            o = _entry(e, fids)
            s = e.get("seen_at") if isinstance(e, dict) else None
            o["seen_at"] = s if isinstance(s, (int, float)) and not isinstance(s, bool) else 0
            lib["orphans"][p] = o
    if isinstance(raw.get("updated_at"), str):
        lib["updated_at"] = raw["updated_at"]
    return lib


def load(data_dir="data") -> dict:
    """library.json ou bibliothèque vide — jamais d'exception. Backward : tout general."""
    try:
        with open(path(data_dir), encoding="utf-8") as f:
            raw = json.load(f)
    except Exception:
        return new()
    return _norm(raw)


def save(lib, data_dir="data") -> None:
    """Écriture atomique (tmp + os.replace), skip si contenu inchangé, jamais d'exception."""
    s = _norm(lib)
    body = json.dumps({k: v for k, v in s.items() if k != "updated_at"}, sort_keys=True)
    with _LOCK:
        try:
            full = path(data_dir)
            if _LAST.get(full) == body and os.path.exists(full):
                return
            os.makedirs(data_dir, exist_ok=True)
            tmp = full + ".tmp"
            s["updated_at"] = datetime.datetime.now(datetime.timezone.utc).isoformat()
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(s, f, ensure_ascii=False)
            os.replace(tmp, full)
            _LAST[full] = body
        except Exception:
            pass                    # règle projet : jamais de crash pour une I/O disque


def _prep(lib) -> list[dict]:
    """Garantit les conteneurs + general ; renvoie la liste des dossiers vivants."""
    if not isinstance(lib.get("tracks"), dict):
        lib["tracks"] = {}
    if not isinstance(lib.get("orphans"), dict):
        lib["orphans"] = {}
    fl = lib.get("folders")
    if not isinstance(fl, list):
        fl = []
    lib["folders"] = fl = [f for f in fl if isinstance(f, dict) and isinstance(f.get("id"), str)]
    if not any(f["id"] == GENERAL for f in fl):
        fl.insert(0, {"id": GENERAL, "name": "Général", "autofill": True})
    lib.setdefault("version", 1)
    lib.setdefault("updated_at", None)
    return fl


def _fids(lib) -> set:
    return {f["id"] for f in _prep(lib)}


def _find(lib, fid):
    return next((f for f in _prep(lib) if f["id"] == fid), None)


def _paths(paths) -> list[str]:
    if isinstance(paths, str):
        paths = [paths]
    if not isinstance(paths, (list, tuple, set)):
        return []
    return [p for p in paths if isinstance(p, str) and p]


def meta(lib, path) -> dict:
    """{"folder","autofill"} d'un path ; inconnu ou dossier disparu -> general."""
    with _LOCK:
        fids = _fids(lib)
        e = lib["tracks"].get(path if isinstance(path, str) else str(path))
    fid = e.get("folder") if isinstance(e, dict) else None
    a = e.get("autofill") if isinstance(e, dict) else None
    return {"folder": fid if fid in fids else GENERAL,
            "autofill": a if isinstance(a, bool) or a is None else None}


def folder_of(lib, path) -> str:
    return meta(lib, path)["folder"]


def folders(lib) -> list[dict]:
    """[{id,name,autofill}] dans l'ordre d'affichage (general en tête)."""
    with _LOCK:
        return [dict(f) for f in _prep(lib)]


def create_folder(lib, name) -> dict | str:
    """Nouveau dossier (id stable f_<hex>, autofill True par défaut) ou message d'erreur."""
    with _LOCK:
        fl = _prep(lib)
        n = _name(name)
        if n is None:
            return "nom invalide (1 à 40 caractères)"
        if len(fl) >= MAX_FOLDERS:
            return f"maximum {MAX_FOLDERS} dossiers"
        low = n.lower()
        if any(str(f.get("name", "")).strip().lower() == low for f in fl):
            return "ce nom existe déjà"
        ids = {f["id"] for f in fl}
        fid = "f_" + os.urandom(4).hex()
        while fid in ids:
            fid = "f_" + os.urandom(4).hex()
        fl.append({"id": fid, "name": n, "autofill": True})
        return {"id": fid, "name": n, "autofill": True}


def rename_folder(lib, fid, name) -> bool | str:
    with _LOCK:
        fl = _prep(lib)
        f = next((x for x in fl if x["id"] == fid), None)
        if f is None:
            return "dossier inconnu"
        n = _name(name)
        if n is None:
            return "nom invalide (1 à 40 caractères)"
        low = n.lower()
        if any(x is not f and str(x.get("name", "")).strip().lower() == low for x in fl):
            return "ce nom existe déjà"
        f["name"] = n
        return True


def delete_folder(lib, fid) -> bool | str:
    """Supprime un dossier (jamais general) ; ses tracks/orphelins repassent en general."""
    with _LOCK:
        fl = _prep(lib)
        if fid == GENERAL:
            return "le dossier Général est indestructible"
        f = next((x for x in fl if x["id"] == fid), None)
        if f is None:
            return "dossier inconnu"
        fl.remove(f)
        for e in list(lib["tracks"].values()) + list(lib["orphans"].values()):
            if isinstance(e, dict) and e.get("folder") == fid:
                e["folder"] = GENERAL
        return True


def assign(lib, paths, fid) -> int:
    """Assigne des paths à un dossier ; renvoie le nombre d'entrées changées."""
    with _LOCK:
        if fid not in _fids(lib):
            return 0
        n = 0
        for p in _paths(paths):
            e = lib["tracks"].setdefault(p, {"folder": GENERAL, "autofill": None,
                                             "size": 0, "mtime": 0.0})
            if e.get("folder") != fid:
                e["folder"] = fid
                n += 1
        return n


def set_track_autofill(lib, paths, value) -> int:
    """Override par piste True|False|None (hérite) ; renvoie le nombre de changements."""
    if not (isinstance(value, bool) or value is None):
        return 0
    with _LOCK:
        _prep(lib)
        n = 0
        for p in _paths(paths):
            e = lib["tracks"].setdefault(p, {"folder": GENERAL, "autofill": None,
                                             "size": 0, "mtime": 0.0})
            if e.get("autofill") != value:
                e["autofill"] = value
                n += 1
        return n


def set_folder_autofill(lib, fid, enabled) -> bool:
    with _LOCK:
        f = _find(lib, fid)
        if f is None or not isinstance(enabled, bool):
            return False
        f["autofill"] = enabled
        return True


def _sig(row):
    """(size, mtime) exploitables, sinon (None, None) — pas de match sans signature."""
    s, m = row.get("size"), row.get("mtime")
    ok = lambda v: isinstance(v, (int, float)) and not isinstance(v, bool)
    return (s, m) if ok(s) and ok(m) else (None, None)


def _match(orphans, size, mtime):
    """L'orphelin UNIQUE de même (size,mtime) ; ambigu -> None (aucune devinette).

    Lecture seule : l'orphelin reste jusqu'au TTL/cap, pour qu'une copie du même
    fichier (même taille+mtime) récupère aussi son dossier."""
    hits = [o for o in orphans.values()
            if o.get("size") == size and o.get("mtime") == mtime]
    return hits[0] if len(hits) == 1 else None


def _prune(lib, ttl_days) -> int:
    """TTL puis cap (les plus récents gardés). Appelant détient _LOCK."""
    orphans = lib["orphans"]
    try:
        ttl = max(float(ttl_days), 0.0) * 86400
    except (TypeError, ValueError):
        ttl = ORPHAN_TTL
    lim = time.time() - ttl
    dead = [p for p, o in orphans.items() if float(o.get("seen_at") or 0) < lim]
    for p in dead:
        orphans.pop(p, None)
    n = len(dead)
    if len(orphans) > ORPHAN_CAP:
        keep = dict(sorted(orphans.items(),
                           key=lambda kv: float(kv[1].get("seen_at") or 0),
                           reverse=True)[:ORPHAN_CAP])
        for p in [p for p in orphans if p not in keep]:
            orphans.pop(p, None)
            n += 1
    return n


def prune_orphans(lib, ttl_days=30) -> int:
    """Supprime les orphelins expirés puis plafonne à 500 ; renvoie le nombre retiré."""
    with _LOCK:
        _prep(lib)
        return _prune(lib, ttl_days)


def reconcile(lib, rows, *, full=False) -> dict:
    """Aligne `tracks` sur un scan (rows [{path,size?,mtime?}]).

    full=True : disparus -> orphelins AVANT les nouveaux (un renommage dans le même
    scan retrouve son dossier), puis TTL/cap. full=False : ajoute seulement, ne purge rien.
    Retour {"added","restored","missing","pruned","total"}.
    """
    stats = {"added": 0, "restored": 0, "missing": 0, "pruned": 0, "total": 0}
    with _LOCK:
        _prep(lib)
        tracks, orphans = lib["tracks"], lib["orphans"]
        seen, sigs = set(), []
        for r in rows or []:
            if not isinstance(r, dict):
                continue
            p = r.get("path")
            if not isinstance(p, str) or not p or p in seen:
                continue
            seen.add(p)
            sigs.append((p, _sig(r)))
        if full:
            for p in [p for p in tracks if p not in seen]:
                orphans[p] = {**tracks.pop(p), "seen_at": time.time()}
                stats["missing"] += 1
        for p, (size, mtime) in sigs:
            e = tracks.get(p)
            if e is not None:
                if size is not None:
                    e["size"], e["mtime"] = size, mtime
                continue
            o = orphans.pop(p, None)                  # même chemin réapparu
            if o is None and size is not None:
                o = _match(orphans, size, mtime)     # renommage/déplacement unique
            if o is not None:
                tracks[p] = {**o,
                             "size": size if size is not None else o.get("size", 0),
                             "mtime": mtime if mtime is not None else o.get("mtime", 0)}
                stats["restored"] += 1
            else:
                tracks[p] = {"folder": GENERAL, "autofill": None,
                             "size": size or 0, "mtime": mtime or 0}
                stats["added"] += 1
        if full:
            stats["pruned"] = _prune(lib, 30)
        stats["total"] = len(tracks)
    return stats
